use axum::extract::{Extension, Path, State, Query};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::Form;
use maud::{Markup, html};
use serde::Deserialize;
use serde_json::json;
use sqlx::PgConnection;

use crate::auth::{empreinte, jeton};
use crate::droits::{Role, Utilisateur};
use crate::erreurs::{Erreur, Resultat};
use crate::vues::{Cadre, Msg, a_corriger, aller, champ, choix, coche, feuille, ic, initiales};
use crate::{Etat, journal};

/// Adresse nettoyée, ou rien si elle ne peut pas être une adresse.
pub fn email_valable(s: &str) -> Option<String> {
    let e = s.trim().to_lowercase();
    let (avant, domaine) = e.split_once('@')?;
    let bon = !avant.is_empty()
        && domaine.contains('.')
        && !domaine.starts_with('.')
        && !domaine.ends_with('.')
        && !domaine.contains('@')
        && e.len() <= 200
        && !e.chars().any(|c| c.is_whitespace() || c.is_control() || "<>\",;".contains(c));
    bon.then_some(e)
}

#[derive(sqlx::FromRow)]
struct Compte {
    id: i64,
    nom: String,
    email: String,
    role: Role,
    sante: bool,
    actif: bool,
    pret: bool,
    double: bool,
}
const COMPTE: &str = "SELECT id, nom, email, role, sante, actif, mot_de_passe IS NOT NULL AS pret, totp IS NOT NULL AS double FROM utilisateur";

pub async fn liste(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Query(q): Query<Msg>) -> Resultat {
    let l: Vec<Compte> = sqlx::query_as(&format!("{COMPTE} ORDER BY actif DESC, nom")).fetch_all(&st.db).await?;
    let c = Cadre::charger(&st, &u, "utilisateurs", q.m).await?;
    Ok(c.page("Comptes", html! {
        div.ttl { h1 { "Comptes" } button.rd2 hx-get="/utilisateurs/nouveau" hx-target="#dlg" aria-label="Ajouter un compte" { (ic("ajouter")) } }
        div.g.esp { @for c in &l {
            button.r hx-get={"/utilisateurs/" (c.id)} hx-target="#dlg" {
                (initiales(&c.nom, ""))
                div { strong { (c.nom) } small { (c.role.libelle()) @if !c.actif { " · désactivé" } @else if !c.pret { " · " span.att { "invitation en attente" } } } }
                (ic("suite"))
            }
        } }
    }).into_response())
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Saisie {
    nom: String,
    email: String,
    role: String,
    sante: Option<String>,
    actif: Option<String>,
}
fn champs(s: &Saisie) -> Markup {
    let roles: Vec<(String, String)> = Role::TOUS.iter().map(|r| (r.code().into(), r.libelle().into())).collect();
    html! {
        div.g { (champ("nom", "Nom", &s.nom, "text", true)) (champ("email", "E-mail", &s.email, "email", true)) (choix("role", "Rôle", &s.role, &roles)) (coche("sante", "Voir les infos de santé", s.sante.is_some(), false)) }
        p.foot { "L'accès à la santé concerne le rôle Saisie. Un administrateur l'a toujours." }
    }
}
fn verifier(s: &Saisie) -> Result<(String, String, Role), &'static str> {
    let nom = s.nom.trim();
    let role = Role::TOUS.into_iter().find(|r| r.code() == s.role).ok_or("Choisissez un rôle.")?;
    let email = email_valable(&s.email).ok_or("Cette adresse e-mail n'est pas valable.")?;
    if nom.is_empty() || nom.chars().count() > 100 || nom.chars().any(char::is_control) {
        return Err("Indiquez un nom.");
    }
    Ok((nom.into(), email, role))
}
fn doublon(e: &sqlx::Error) -> bool {
    e.as_database_error().is_some_and(|d| d.is_unique_violation())
}

fn vue_nouveau(s: &Saisie, e: Option<&str>) -> Markup {
    feuille("Nouveau compte", Some("/utilisateurs/nouveau"), e, html! { (champs(s)) button.p.esp { "Créer et obtenir le lien" } })
}
pub async fn nouveau() -> Markup {
    vue_nouveau(&Saisie { role: "saisie".into(), ..Default::default() }, None)
}
pub async fn creer(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, h: HeaderMap, Form(s): Form<Saisie>) -> Resultat {
    let (nom, email, role) = match verifier(&s) {
        Ok(v) => v,
        Err(e) => return Ok(a_corriger(vue_nouveau(&s, Some(e)))),
    };
    let mut tx = st.db.begin().await?;
    let id: i64 = match sqlx::query_scalar("INSERT INTO utilisateur (nom, email, role, sante) VALUES ($1,$2,$3,$4) RETURNING id")
        .bind(&nom).bind(&email).bind(role).bind(s.sante.is_some())
        .fetch_one(&mut *tx).await
    {
        Ok(i) => i,
        Err(e) if doublon(&e) => return Ok(a_corriger(vue_nouveau(&s, Some("Un compte existe déjà avec cette adresse.")))),
        Err(e) => return Err(e.into()),
    };
    journal::ecrire(&mut tx, Some(u.id), "creation", "utilisateur", Some(id), json!({"nom": nom, "role": role})).await?;
    let j = preparer_lien(&mut tx, Some(u.id), id).await?;
    tx.commit().await?;
    Ok(vue_lien(&st, &h, &nom, &j))
}

/// Un nouveau lien annule le précédent.
async fn preparer_lien(c: &mut PgConnection, auteur: Option<i64>, id: i64) -> sqlx::Result<String> {
    let j = jeton();
    sqlx::query("INSERT INTO invitation (empreinte, utilisateur_id, expire_le) VALUES ($1,$2, now() + interval '7 days')
                 ON CONFLICT (utilisateur_id) DO UPDATE SET empreinte = excluded.empreinte, expire_le = excluded.expire_le")
        .bind(empreinte(&j)).bind(id).execute(&mut *c).await?;
    journal::ecrire(c, auteur, "invitation", "utilisateur", Some(id), json!({})).await?;
    Ok(j)
}
/// Depuis le serveur seulement : rend l'accès à un compte actif quand plus aucun administrateur ne peut le faire.
pub async fn lien_de_secours(db: &sqlx::PgPool, email: &str) -> anyhow::Result<String> {
    let mut tx = db.begin().await?;
    let id: Option<i64> = sqlx::query_scalar("SELECT id FROM utilisateur WHERE email = $1 AND actif").bind(email.trim().to_lowercase()).fetch_optional(&mut *tx).await?;
    let Some(id) = id else { anyhow::bail!("aucun compte actif avec cette adresse") };
    let j = preparer_lien(&mut tx, None, id).await?;
    super::securite::retirer(&mut tx, None, id).await?;
    tx.commit().await?;
    Ok(j)
}
fn vue_lien(st: &Etat, h: &HeaderMap, nom: &str, j: &str) -> Response {
    let hote = h.get("host").and_then(|v| v.to_str().ok()).unwrap_or("");
    let lien = format!("{}://{hote}/invitation/{j}", if st.cookie_sur { "https" } else { "http" });
    feuille("Lien personnel", None, None, html! {
        p.msg { "Envoyez ce lien à " b { (nom) } ". Il sert une seule fois, pendant 7 jours, et ne sera plus affiché." }
        div.g { label.f { input #lien readonly value=(lien) aria-label="Lien d'invitation"; } }
        button.p.esp type="button" data-copier="#lien" { "Copier le lien" }
    }).into_response()
}

fn vue_fiche(c: &Compte, s: &Saisie, e: Option<&str>) -> Markup {
    feuille(&c.nom, Some(&format!("/utilisateurs/{}", c.id)), e, html! {
        (champs(s))
        div.g.esp { (coche("actif", "Compte actif", s.actif.is_some(), false)) }
        button.p.esp { "Enregistrer" }
        button.t.esp type="button" hx-post={"/utilisateurs/" (c.id) "/invitation"} hx-target="#dlg" { "Créer un nouveau lien de mot de passe" }
        @if c.double { button.t.ko.esp type="button" hx-post={"/utilisateurs/" (c.id) "/double"} hx-target="#dlg" { "Réinitialiser la double authentification" } p.foot { "Seulement si la personne a perdu son téléphone et ses codes de secours. Vérifiez que la demande vient bien d'elle." } }
    })
}
async fn compte(st: &Etat, id: i64) -> Resultat<Compte> {
    sqlx::query_as(&format!("{COMPTE} WHERE id = $1")).bind(id).fetch_optional(&st.db).await?.ok_or(Erreur::Introuvable)
}
pub async fn fiche(State(st): State<Etat>, Path(id): Path<i64>) -> Resultat {
    let c = compte(&st, id).await?;
    let oui = |b: bool| b.then(|| "1".to_string());
    let s = Saisie { nom: c.nom.clone(), email: c.email.clone(), role: c.role.code().into(), sante: oui(c.sante), actif: oui(c.actif) };
    Ok(vue_fiche(&c, &s, None).into_response())
}
pub async fn enregistrer(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>, Form(s): Form<Saisie>) -> Resultat {
    let c = compte(&st, id).await?;
    let refuser = |e: &str| Ok(a_corriger(vue_fiche(&c, &s, Some(e))));
    let (nom, email, role) = match verifier(&s) {
        Ok(v) => v,
        Err(e) => return refuser(e),
    };
    let actif = s.actif.is_some();
    let mut tx = st.db.begin().await?;
    // Verrouiller tous les administrateurs : deux retraits simultanés ne peuvent pas vider la liste.
    let admins: Vec<i64> = sqlx::query_scalar("SELECT id FROM utilisateur WHERE role = 'admin' AND actif ORDER BY id FOR UPDATE").fetch_all(&mut *tx).await?;
    if admins == [id] && (!actif || role != Role::Admin) {
        return refuser("C'est le dernier administrateur actif : nommez-en un autre d'abord.");
    }
    match sqlx::query("UPDATE utilisateur SET nom=$1, email=$2, role=$3, sante=$4, actif=$5 WHERE id=$6")
        .bind(&nom).bind(&email).bind(role).bind(s.sante.is_some()).bind(actif).bind(id)
        .execute(&mut *tx).await
    {
        Err(e) if doublon(&e) => return refuser("Un compte existe déjà avec cette adresse."),
        r => r?,
    };
    if !actif {
        sqlx::query("DELETE FROM session WHERE utilisateur_id = $1").bind(id).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM invitation WHERE utilisateur_id = $1").bind(id).execute(&mut *tx).await?;
    }
    journal::ecrire(&mut tx, Some(u.id), "modification", "utilisateur", Some(id), json!({
        "avant": {"nom": c.nom, "email": c.email, "role": c.role, "sante": c.sante, "actif": c.actif},
        "apres": {"nom": nom, "email": email, "role": role, "sante": s.sante.is_some(), "actif": actif}
    })).await?;
    tx.commit().await?;
    Ok(aller("/utilisateurs?m=compte"))
}
/// Jamais sur son propre compte : une session laissée ouverte suffirait à retirer la protection.
pub async fn retirer_double(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>) -> Resultat {
    let c = compte(&st, id).await?;
    if id == u.id || !c.double {
        return Err(Erreur::Introuvable);
    }
    let mut tx = st.db.begin().await?;
    super::securite::retirer(&mut tx, Some(u.id), id).await?;
    sqlx::query("DELETE FROM session WHERE utilisateur_id = $1").bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(aller("/utilisateurs?m=double"))
}
pub async fn inviter(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, h: HeaderMap, Path(id): Path<i64>) -> Resultat {
    let c = compte(&st, id).await?;
    if !c.actif {
        return Err(Erreur::Interdit);
    }
    let mut tx = st.db.begin().await?;
    let j = preparer_lien(&mut tx, Some(u.id), id).await?;
    tx.commit().await?;
    Ok(vue_lien(&st, &h, &c.nom, &j))
}

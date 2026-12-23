//! Appel par cours, et planning des cours.
use axum::Form;
use axum::extract::{Extension, Path, Query, State};
use axum::response::IntoResponse;
use chrono::{Datelike, Days, Local, NaiveDate, NaiveTime};
use maud::{Markup, html};
use serde::Deserialize;
use serde_json::json;
use sqlx::PgPool;

use super::adherents::{Adherent, Contexte, auj, inscrits, un};
use crate::droits::{Action, Role, Utilisateur};
use crate::erreurs::{Erreur, Resultat};
use crate::metier::{JOURS, age, mois, trouve};
use crate::vues::{Cadre, a_corriger, aller, champ, choix, coche, feuille, ic, info, initiales};
use crate::{Etat, journal};

#[derive(Clone, sqlx::FromRow)]
pub struct Creneau {
    pub id: i64,
    pub jour: i32,
    pub debut: NaiveTime,
    pub fin: NaiveTime,
    pub cours: String,
    pub lieu_id: i64,
    pub lieu: String,
    pub actif: bool,
}
impl Creneau {
    pub fn titre(&self) -> &str {
        if self.cours.is_empty() { "Tous les cours" } else { &self.cours }
    }
    pub fn horaire(&self) -> String {
        format!("{} à {}", self.debut.format("%Hh%M"), self.fin.format("%Hh%M"))
    }
}
pub async fn planning(db: &PgPool) -> sqlx::Result<Vec<Creneau>> {
    sqlx::query_as("SELECT c.id, c.jour, c.debut, c.fin, c.cours, c.lieu_id, l.nom AS lieu, c.actif FROM creneau c JOIN lieu l ON l.id = c.lieu_id ORDER BY c.jour, c.debut, c.id").fetch_all(db).await
}
fn jour(d: NaiveDate) -> i32 {
    d.weekday().number_from_monday() as i32
}
fn en_toutes_lettres(d: NaiveDate) -> String {
    format!("{} {} {}", JOURS[jour(d) as usize - 1], d.day(), mois(d))
}
/// Jour avec cours le plus proche, en avançant ou en reculant. Ne dépasse pas aujourd'hui.
fn voisin(p: &[Creneau], d: NaiveDate, avant: bool) -> Option<NaiveDate> {
    (1..=7).filter_map(|i| if avant { d.checked_sub_days(Days::new(i)) } else { d.checked_add_days(Days::new(i)) }).find(|x| *x <= auj() && p.iter().any(|c| c.jour == jour(*x)))
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Demande {
    le: String,
    cours: String,
    m: Option<String>,
}
fn lien(le: NaiveDate, cours: i64) -> String {
    format!("/presences?le={le}&cours={cours}")
}
/// Le contact et la santé servent pendant le cours : le professeur y a droit.
fn voit_sante(u: &Utilisateur) -> bool {
    u.role == Role::Professeur || u.peut(Action::VoirSante)
}

fn ligne(a: &Adherent, k: &Creneau, le: NaiveDate, present: bool, sante: bool) -> Markup {
    let ailleurs = a.lieu_id != Some(k.lieu_id);
    html! {
        div.r.on2[present] id={"x" (a.id)} {
            button.lg hx-post="/presences" hx-vals=(json!({"personne": a.id, "cours": k.id, "le": le, "present": if present { "0" } else { "1" }})) hx-target={"#x" (a.id)} hx-swap="outerHTML" aria-pressed=(present) {
                span.pr { (ic("ok")) }
                div { strong { (a.prenom) " " (a.nom) } small { @if ailleurs { "Vient de " (a.lieu.as_deref().unwrap_or("")) } @else { (age(auj(), a.naissance)) " ans" @if !a.grade.is_empty() { ", " (a.grade.to_lowercase()) } } @if sante { ", " span.att { "info santé" } } } }
            }
            button.rd2 hx-get={"/presences/contact/" (a.id)} hx-target="#dlg" aria-label={"Contact de " (a.prenom)} { (ic("tel")) }
        }
    }
}
fn compte(n: i64, dehors: bool) -> Markup {
    html! { b #presents hx-swap-oob=[dehors.then_some("true")] { (n) " présent" @if n > 1 { "s" } } }
}
async fn presents(db: &PgPool, k: i64, le: NaiveDate) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT (SELECT count(*) FROM presence p WHERE p.seance_id = s.id) + (SELECT count(*) FROM invite i WHERE i.seance_id = s.id) FROM seance s WHERE s.creneau_id = $1 AND s.le = $2").bind(k).bind(le).fetch_optional(db).await.map(|n| n.unwrap_or(0))
}

pub async fn voir(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Query(d): Query<Demande>) -> Resultat {
    let tous = planning(&st.db).await?;
    let actifs: Vec<Creneau> = tous.iter().filter(|c| c.actif).cloned().collect();
    let admin = u.peut(Action::Administrer);
    let cadre = Cadre::charger(&st, &u, "presences", d.m).await?;
    // Un cours retiré du planning reste consultable par son adresse.
    let demande = d.cours.parse::<i64>().ok().and_then(|i| tous.iter().find(|c| c.id == i));
    let le = d.le.parse::<NaiveDate>().ok().filter(|x| *x <= auj()).or_else(|| if actifs.iter().any(|c| c.jour == jour(auj())) { Some(auj()) } else { voisin(&actifs, auj(), true) });
    let Some(le) = le.filter(|_| !actifs.is_empty()) else {
        return Ok(cadre.page("Présences", html! {
            h1 { "Présences" }
            div.g.esp { p.empty { "Le planning est vide. " @if admin { "Ajoutez vos cours pour pouvoir faire l'appel." } @else { "Un administrateur doit d'abord ajouter les cours." } } }
            @if admin { button.p.esp hx-get="/reglages/creneau?retour=presences" hx-target="#dlg" { "Ajouter un cours" } }
        }).into_response());
    };
    let du_jour: Vec<&Creneau> = actifs.iter().filter(|c| c.jour == jour(le)).collect();
    let heure = Local::now().time();
    // Aujourd'hui : le cours commencé en dernier, ou le premier de la journée.
    let k = demande.filter(|c| c.jour == jour(le)).or_else(|| if le == auj() { du_jour.iter().rev().find(|c| c.debut <= heure).copied() } else { None }).or(du_jour.first().copied());
    let mut nombres = vec![];
    for c in &du_jour {
        nombres.push(presents(&st.db, c.id, le).await?);
    }
    let (avant, apres) = (voisin(&actifs, le, true), voisin(&actifs, le, false));
    let liste = match k {
        None => html! { div.g { p.empty { "Pas de cours ce jour-là" } } },
        Some(k) => {
            let c = Contexte::charger(&st.db).await?;
            let la: Vec<i64> = sqlx::query_scalar("SELECT p.personne_id FROM presence p JOIN seance s ON s.id = p.seance_id WHERE s.creneau_id = $1 AND s.le = $2").bind(k.id).bind(le).fetch_all(&st.db).await?;
            let habitues: Vec<i64> = sqlx::query_scalar("SELECT DISTINCT p.personne_id FROM presence p JOIN seance s ON s.id = p.seance_id WHERE s.creneau_id = $1 AND s.le BETWEEN $2::date - 60 AND $2::date").bind(k.id).bind(le).fetch_all(&st.db).await?;
            let sante: Vec<i64> = if voit_sante(&u) { sqlx::query_scalar("SELECT personne_id FROM sante").fetch_all(&st.db).await? } else { vec![] };
            let invites: Vec<(i64, String)> = sqlx::query_as("SELECT i.id, i.nom FROM invite i JOIN seance s ON s.id = i.seance_id WHERE s.creneau_id = $1 AND s.le = $2 ORDER BY i.id").bind(k.id).bind(le).fetch_all(&st.db).await?;
            let mut l = inscrits(&st.db, &c).await?;
            l.retain(|a| habitues.contains(&a.id) || (a.lieu_id == Some(k.lieu_id) && (k.cours.is_empty() || c.categorie(a.naissance).is_some_and(|x| x.cours == k.cours))));
            l.sort_by_key(|a| a.cle());
            html! {
                div.cnt.esp { (compte(la.len() as i64 + invites.len() as i64, false)) span { (l.len()) " dans la liste" } }
                div.g {
                    @for a in &l { (ligne(a, k, le, la.contains(&a.id), sante.contains(&a.id))) }
                    @for (i, n) in &invites { div.r.on2 { span.pr { (ic("ok")) } div { strong { (n) } small { "Invité ou essai" } } button.t hx-post="/presences/invite" hx-vals=(json!({"retirer": i, "cours": k.id, "le": le})) hx-target="#dlg" { "Retirer" } } }
                    @if l.is_empty() && invites.is_empty() { p.empty { "Personne dans la liste. Cherchez un adhérent ci-dessous." } }
                }
                h2 { "Ajouter quelqu'un" }
                label.s { (ic("chercher")) input type="search" name="q" placeholder="Adhérent d'un autre lieu, ou invité" aria-label="Chercher un adhérent ou saisir un invité" autocomplete="off"
                    hx-get={"/presences/chercher?cours=" (k.id) "&le=" (le)} hx-trigger="input changed delay:250ms" hx-target="#trouves"; }
                div #trouves.esp {}
                p.foot { "Chaque appui est enregistré tout de suite." }
            }
        }
    };
    Ok(cadre.page("Présences", html! {
        h1 { "Présences" }
        div.dn {
            @if let Some(d) = avant { a.rd2 href={"/presences?le=" (d)} aria-label="Jour de cours précédent" { (ic("retour")) } } @else { span.rd2 {} }
            strong { (en_toutes_lettres(le)) @if le == auj() { br; small { "Aujourd'hui" } } }
            @if let Some(d) = apres { a.rd2 href={"/presences?le=" (d)} aria-label="Jour de cours suivant" { (ic("suivant")) } } @else { span.rd2 {} }
        }
        div.g { @for (c, n) in du_jour.iter().zip(&nombres) {
            @let ici = k.is_some_and(|k| k.id == c.id);
            a.r href=(lien(le, c.id)) aria-current=[ici.then_some("true")] {
                span.pt { @if ici { (ic("ok")) } }
                div { strong { (c.titre()) } small { (c.horaire()) ", " (c.lieu) } }
                @if *n > 0 { span.sub.num { (n) } }
            }
        } }
        (liste)
    }).into_response())
}

#[derive(Deserialize)]
pub struct Pointage {
    personne: i64,
    cours: i64,
    le: NaiveDate,
    present: String,
}
/// Le cours doit avoir lieu ce jour de la semaine, et pas dans le futur.
async fn verifier(st: &Etat, cours: i64, le: NaiveDate) -> Resultat<Creneau> {
    let k = planning(&st.db).await?.into_iter().find(|k| k.id == cours).ok_or(Erreur::Introuvable)?;
    if k.jour != jour(le) || le > auj() || le < auj() - Days::new(400) {
        return Err(Erreur::Introuvable);
    }
    Ok(k)
}
async fn seance(c: &mut sqlx::PgConnection, k: i64, le: NaiveDate) -> sqlx::Result<i64> {
    sqlx::query("INSERT INTO seance (creneau_id, le) VALUES ($1,$2) ON CONFLICT DO NOTHING").bind(k).bind(le).execute(&mut *c).await?;
    sqlx::query_scalar("SELECT id FROM seance WHERE creneau_id = $1 AND le = $2").bind(k).bind(le).fetch_one(c).await
}
pub async fn pointer(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, h: axum::http::HeaderMap, Form(p): Form<Pointage>) -> Resultat {
    let k = verifier(&st, p.cours, p.le).await?;
    let c = Contexte::charger(&st.db).await?;
    let a = un(&st.db, &c, p.personne).await?;
    if a.adhesion_id.is_none() {
        return Err(Erreur::Introuvable);
    }
    let oui = p.present == "1";
    let mut tx = st.db.begin().await?;
    let s = seance(&mut tx, k.id, p.le).await?;
    if oui {
        sqlx::query("INSERT INTO presence (seance_id, personne_id, auteur_id) VALUES ($1,$2,$3) ON CONFLICT DO NOTHING").bind(s).bind(a.id).bind(u.id).execute(&mut *tx).await?;
    } else {
        sqlx::query("DELETE FROM presence WHERE seance_id = $1 AND personne_id = $2").bind(s).bind(a.id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    // Ajout depuis la recherche : la personne n'est pas encore dans la liste affichée.
    if h.get("hx-target").is_some_and(|t| t == "dlg") {
        return Ok(aller(&lien(p.le, k.id)));
    }
    let sante: bool = voit_sante(&u) && sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM sante WHERE personne_id = $1)").bind(a.id).fetch_one(&st.db).await?;
    Ok(html! { (ligne(&a, &k, p.le, oui, sante)) (compte(presents(&st.db, k.id, p.le).await?, true)) }.into_response())
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Recherche {
    q: String,
    cours: i64,
    le: NaiveDate,
}
pub async fn chercher(State(st): State<Etat>, Query(r): Query<Recherche>) -> Resultat {
    let q: String = r.q.trim().chars().filter(|c| !c.is_control()).take(80).collect();
    if q.chars().count() < 2 {
        return Ok("".into_response());
    }
    let c = Contexte::charger(&st.db).await?;
    let mut l = inscrits(&st.db, &c).await?;
    l.retain(|a| trouve(&q, &format!("{} {}", a.prenom, a.nom)));
    l.sort_by_key(|a| a.cle());
    Ok(html! { div.g {
        @for a in l.iter().take(8) { button.r hx-post="/presences" hx-vals=(json!({"personne": a.id, "cours": r.cours, "le": r.le, "present": "1"})) hx-target="#dlg" {
            (initiales(&a.prenom, &a.nom)) div { strong { (a.prenom) " " (a.nom) } small { (age(auj(), a.naissance)) " ans" @if let Some(l) = &a.lieu { ", " (l) } } } span.t { "Présent" }
        } }
        button.r.t hx-post="/presences/invite" hx-vals=(json!({"nom": q, "cours": r.cours, "le": r.le})) hx-target="#dlg" { "Ajouter « " (q) " » comme invité ou essai" }
    } }.into_response())
}
#[derive(Deserialize)]
pub struct Invite {
    cours: i64,
    le: NaiveDate,
    #[serde(default)]
    nom: String,
    retirer: Option<i64>,
}
pub async fn invite(State(st): State<Etat>, Form(i): Form<Invite>) -> Resultat {
    let k = verifier(&st, i.cours, i.le).await?;
    let nom: String = i.nom.trim().chars().filter(|c| !c.is_control()).take(80).collect();
    let mut tx = st.db.begin().await?;
    let s = seance(&mut tx, k.id, i.le).await?;
    if let Some(r) = i.retirer {
        sqlx::query("DELETE FROM invite WHERE id = $1 AND seance_id = $2").bind(r).bind(s).execute(&mut *tx).await?;
    } else if !nom.is_empty() {
        sqlx::query("INSERT INTO invite (seance_id, nom) VALUES ($1,$2) ON CONFLICT DO NOTHING").bind(s).bind(&nom).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(aller(&lien(i.le, k.id)))
}

pub async fn contact(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let a = un(&st.db, &c, id).await?;
    if a.adhesion_id.is_none() {
        return Err(Erreur::Introuvable);
    }
    let mut sante: Option<String> = None;
    if voit_sante(&u) {
        let mut tx = st.db.begin().await?;
        sante = sqlx::query_scalar("SELECT texte FROM sante WHERE personne_id = $1").bind(id).fetch_optional(&mut *tx).await?;
        if sante.is_some() {
            journal::ecrire(&mut tx, Some(u.id), "consultation", "sante", Some(id), json!({})).await?;
        }
        tx.commit().await?;
    }
    let tels: Vec<(&str, &String)> = [("Téléphone 1", &a.tel1), ("Téléphone 2", &a.tel2), ("Son téléphone", &a.tel)].into_iter().filter(|t| !t.1.is_empty()).collect();
    Ok(feuille("Contact", None, None, html! {
        p.msg { b { (a.prenom) " " (a.nom) } ", " (age(auj(), a.naissance)) " ans" }
        div.g {
            @if !a.responsable.is_empty() { (info("Responsable", html! { (a.responsable) })) }
            @for (k, t) in &tels { (info(k, html! { a href={"tel:" (t.replace(' ', ""))} { (t) } })) }
            @if tels.is_empty() { p.empty { "Aucun téléphone enregistré" } }
        }
        @if voit_sante(&u) { h2 { "Santé" } div.g { @if let Some(s) = &sante { p.b.att { (s) } } @else { p.empty { "Rien à signaler" } } } }
    }).into_response())
}

// ---- Planning (réglages) ----
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Fiche {
    id: String,
    jour: String,
    debut: String,
    fin: String,
    cours: String,
    lieu: String,
    actif: Option<String>,
    retour: String,
}
fn vue_creneau(f: &Fiche, c: &Contexte, e: Option<&str>) -> Markup {
    let jours: Vec<(String, String)> = JOURS.iter().enumerate().map(|(i, j)| ((i + 1).to_string(), j.to_string())).collect();
    let cours: Vec<(String, String)> = c.cours().into_iter().map(|k| (k.to_string(), k.to_string())).chain([(String::new(), "Tous les cours".into())]).collect();
    let lieux: Vec<(String, String)> = c.lieux.iter().map(|l| (l.0.to_string(), l.1.clone())).collect();
    feuille(if f.id.is_empty() { "Nouveau cours" } else { "Cours" }, Some("/reglages/creneau"), e, html! {
        input type="hidden" name="id" value=(f.id);
        input type="hidden" name="retour" value=(f.retour);
        div.g {
            (choix("jour", "Jour", &f.jour, &jours)) (champ("debut", "Début", &f.debut, "time", true)) (champ("fin", "Fin", &f.fin, "time", true))
            (choix("cours", "Cours", &f.cours, &cours)) (choix("lieu", "Lieu", &f.lieu, &lieux))
            @if !f.id.is_empty() { (coche("actif", "Au planning", f.actif.is_some(), false)) }
        }
        p.foot { "« Tous les cours » : la liste d'appel reprend tous les adhérents du lieu." }
        button.p.esp { "Enregistrer" }
    })
}
pub async fn creneau(State(st): State<Etat>, Query(q): Query<Fiche>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let f = match q.id.parse::<i64>() {
        Err(_) => Fiche { jour: "1".into(), cours: c.cours().first().map(|x| x.to_string()).unwrap_or_default(), retour: q.retour, ..Default::default() },
        Ok(i) => {
            let k = planning(&st.db).await?.into_iter().find(|k| k.id == i).ok_or(Erreur::Introuvable)?;
            Fiche { id: k.id.to_string(), jour: k.jour.to_string(), debut: k.debut.format("%H:%M").to_string(), fin: k.fin.format("%H:%M").to_string(), cours: k.cours, lieu: k.lieu_id.to_string(), actif: k.actif.then(|| "1".into()), retour: q.retour }
        }
    };
    Ok(vue_creneau(&f, &c, None).into_response())
}
pub async fn enregistrer_creneau(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Form(f): Form<Fiche>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let refuser = |e: &str| Ok(a_corriger(vue_creneau(&f, &c, Some(e))));
    let heure = |s: &str| NaiveTime::parse_from_str(s, "%H:%M").or_else(|_| NaiveTime::parse_from_str(s, "%H:%M:%S")).ok();
    let (Some(debut), Some(fin)) = (heure(&f.debut), heure(&f.fin)) else { return refuser("Indiquez les heures de début et de fin.") };
    if debut >= fin {
        return refuser("L'heure de fin doit être après le début.");
    }
    let Some(jour) = f.jour.parse::<i32>().ok().filter(|j| (1..=7).contains(j)) else { return refuser("Choisissez un jour.") };
    let Some(lieu) = f.lieu.parse::<i64>().ok().filter(|l| c.lieux.iter().any(|x| x.0 == *l)) else { return refuser("Choisissez un lieu.") };
    if !f.cours.is_empty() && !c.cours().contains(&f.cours.as_str()) {
        return refuser("Choisissez un cours.");
    }
    let mut tx = st.db.begin().await?;
    let (id, action) = match f.id.parse::<i64>() {
        Err(_) => (sqlx::query_scalar("INSERT INTO creneau (jour, debut, fin, cours, lieu_id) VALUES ($1,$2,$3,$4,$5) RETURNING id").bind(jour).bind(debut).bind(fin).bind(&f.cours).bind(lieu).fetch_one(&mut *tx).await?, "creation"),
        Ok(i) => {
            let (j, l, k): (i32, i64, String) = sqlx::query_as("SELECT jour, lieu_id, cours FROM creneau WHERE id = $1 FOR UPDATE").bind(i).fetch_optional(&mut *tx).await?.ok_or(Erreur::Introuvable)?;
            let servi: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM seance WHERE creneau_id = $1)").bind(i).fetch_one(&mut *tx).await?;
            if servi && (j, l, &k) != (jour, lieu, &f.cours) {
                return refuser("Des présences existent déjà pour ce cours : son jour, son lieu et son public ne changent plus. Retirez-le du planning et créez-en un autre.");
            }
            sqlx::query("UPDATE creneau SET jour=$1, debut=$2, fin=$3, cours=$4, lieu_id=$5, actif=$6 WHERE id=$7").bind(jour).bind(debut).bind(fin).bind(&f.cours).bind(lieu).bind(f.actif.is_some()).bind(i).execute(&mut *tx).await?;
            (i, "modification")
        }
    };
    journal::ecrire(&mut tx, Some(u.id), action, "creneau", Some(id), json!({"texte": format!("{} {} à {}, {}", JOURS[jour as usize - 1], f.debut, f.fin, if f.cours.is_empty() { "tous les cours" } else { &f.cours })})).await?;
    tx.commit().await?;
    Ok(aller(if f.retour == "presences" { "/presences?m=creneau" } else { "/reglages?m=creneau" }))
}

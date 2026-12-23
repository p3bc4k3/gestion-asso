use axum::extract::{Extension, Query, State};
use axum::response::IntoResponse;
use axum::Form;
use chrono::{DateTime, Local, Utc};
use maud::{Markup, html};
use serde::Deserialize;
use serde_json::{Value, json};

use super::adherents::Contexte;
use crate::droits::Utilisateur;
use crate::erreurs::Resultat;
use crate::metier::{Tarif, centimes, euros};
use crate::vues::{Cadre, Msg, a_corriger, aller, champ, coche, feuille, ic};
use crate::{Etat, journal};

pub async fn voir(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Query(q): Query<Msg>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let cadre = Cadre::charger(&st, &u, "reglages", q.m).await?;
    let l = |t: &str, m: i64| html! { div.r { div { (t) } span.num { (euros(m)) } } };
    Ok(cadre.page("Réglages", html! {
        h1 { "Réglages" }
        h2 { "Tarifs " (c.saison) }
        div.g {
            (l("Cotisation", c.tarif.base)) (l("Tarif réduit", c.tarif.reduit)) (l("Remise fratrie", c.tarif.fratrie)) (l("Pass'Sport", c.tarif.pass)) (l("Montant minimum", c.tarif.plancher))
            div.r { div { "Remise fratrie cumulable" } span { (if c.tarif.cumul_fratrie { "Oui" } else { "Non" }) } }
            button.r.t hx-get="/reglages/tarifs" hx-target="#dlg" { "Modifier les tarifs" }
        }
        p.foot { "Un changement s'applique aux prochaines inscriptions, pas à celles déjà enregistrées." }
        h2 { "Lieux" }
        div.g { @for (_, n) in &c.lieux { div.r { div { (n) } } } button.r.t hx-get="/reglages/lieu" hx-target="#dlg" { "Ajouter un lieu" } }
        h2 { "Catégories" }
        div.g { @for k in &c.categories { div.r { div { (k.nom) br; small { (k.cours) } } span.sub { (k.age_min) @if k.age_max < 100 { " à " (k.age_max) } @else { " et +" } " ans" } } } }
        h2 { "Saison" }
        div.g { div.r { div { "En cours" } span { (c.saison) } } button.r.t hx-get="/reglages/saison" hx-target="#dlg" { "Ouvrir la saison suivante" } }
    }).into_response())
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Tarifs {
    base: String,
    reduit: String,
    fratrie: String,
    pass: String,
    plancher: String,
    cumul: Option<String>,
}
fn montant(c: i64) -> String {
    let c = c.abs();
    if c % 100 == 0 { (c / 100).to_string() } else { format!("{},{:02}", c / 100, c % 100) }
}
fn vue_tarifs(t: &Tarifs, e: Option<&str>) -> Markup {
    feuille("Tarifs", Some("/reglages/tarifs"), e, html! {
        div.g { (champ("base", "Cotisation (€)", &t.base, "text", true)) (champ("reduit", "Tarif réduit : moins (€)", &t.reduit, "text", true)) (champ("fratrie", "Fratrie : moins (€)", &t.fratrie, "text", true)) (champ("pass", "Pass'Sport : moins (€)", &t.pass, "text", true)) (champ("plancher", "Montant minimum (€)", &t.plancher, "text", true)) (coche("cumul", "Fratrie cumulable", t.cumul.is_some(), false)) }
        p.foot { "La remise fratrie s'applique à partir du deuxième inscrit de la famille." }
        button.p.esp { "Enregistrer" }
    })
}
pub async fn tarifs(State(st): State<Etat>) -> Resultat {
    let t = Contexte::charger(&st.db).await?.tarif;
    Ok(vue_tarifs(&Tarifs { base: montant(t.base), reduit: montant(t.reduit), fratrie: montant(t.fratrie), pass: montant(t.pass), plancher: montant(t.plancher), cumul: t.cumul_fratrie.then(|| "1".into()) }, None).into_response())
}
pub async fn enregistrer_tarifs(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Form(t): Form<Tarifs>) -> Resultat {
    let v: Option<Vec<i64>> = [&t.base, &t.reduit, &t.fratrie, &t.pass, &t.plancher].iter().map(|x| centimes(x)).collect();
    let Some(v) = v else { return Ok(a_corriger(vue_tarifs(&t, Some("Vérifiez les montants : des chiffres, avec deux décimales au plus.")))) };
    let n = Tarif { base: v[0], reduit: -v[1], fratrie: -v[2], pass: -v[3], plancher: v[4], cumul_fratrie: t.cumul.is_some() };
    let mut tx = st.db.begin().await?;
    let (id, a): (i64, Value) = sqlx::query_as("SELECT s.id, to_jsonb(s) FROM saison s WHERE s.id = (SELECT saison_id FROM reglages) FOR UPDATE").fetch_one(&mut *tx).await?;
    sqlx::query("UPDATE saison SET base=$1, reduit=$2, fratrie=$3, pass=$4, plancher=$5, cumul_fratrie=$6 WHERE id=$7")
        .bind(n.base).bind(n.reduit).bind(n.fratrie).bind(n.pass).bind(n.plancher).bind(n.cumul_fratrie).bind(id).execute(&mut *tx).await?;
    journal::ecrire(&mut tx, Some(u.id), "tarifs", "saison", Some(id), json!({"avant": a, "apres": {"base": n.base, "reduit": n.reduit, "fratrie": n.fratrie, "pass": n.pass, "plancher": n.plancher, "cumul_fratrie": n.cumul_fratrie}})).await?;
    tx.commit().await?;
    Ok(aller("/reglages?m=tarifs"))
}

#[derive(Deserialize)]
pub struct Lieu {
    nom: String,
}
fn vue_lieu(n: &str, e: Option<&str>) -> Markup {
    feuille("Nouveau lieu", Some("/reglages/lieu"), e, html! { div.g { (champ("nom", "Nom", n, "text", true)) } button.p.esp { "Ajouter" } })
}
pub async fn lieu() -> Markup {
    vue_lieu("", None)
}
pub async fn ajouter_lieu(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Form(l): Form<Lieu>) -> Resultat {
    let nom: String = l.nom.trim().chars().filter(|c| !c.is_control()).take(80).collect();
    if nom.is_empty() {
        return Ok(a_corriger(vue_lieu("", Some("Indiquez un nom."))));
    }
    let mut tx = st.db.begin().await?;
    let id: Option<i64> = sqlx::query_scalar("INSERT INTO lieu (nom) VALUES ($1) ON CONFLICT DO NOTHING RETURNING id").bind(&nom).fetch_optional(&mut *tx).await?;
    if id.is_none() {
        return Ok(a_corriger(vue_lieu(&nom, Some("Ce lieu existe déjà."))));
    }
    journal::ecrire(&mut tx, Some(u.id), "creation", "lieu", id, json!({"nom": nom})).await?;
    tx.commit().await?;
    Ok(aller("/reglages?m=lieu"))
}

pub async fn saison(State(st): State<Etat>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let s = c.annee + 1;
    Ok(feuille("Nouvelle saison", Some("/reglages/saison"), None, html! {
        input type="hidden" name="annee" value=(s);
        p.msg { "Vous allez ouvrir la saison " b { (s) "-" (s + 1) } "." }
        p.msg { "Tous les adhérents passeront dans « Réinscriptions ». Rien n'est effacé : l'ancienne saison reste dans les fiches. Les tarifs sont recopiés et modifiables ensuite." }
        p.msg.att { "Il n'y a pas de bouton pour revenir en arrière." }
        button.p.esp { "Ouvrir la saison" }
    }).into_response())
}
#[derive(Deserialize)]
pub struct Ouverture {
    annee: i32,
}
pub async fn ouvrir_saison(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Form(o): Form<Ouverture>) -> Resultat {
    let mut tx = st.db.begin().await?;
    let (id, annee): (i64, i32) = sqlx::query_as("SELECT s.id, s.annee FROM reglages r JOIN saison s ON s.id = r.saison_id FOR UPDATE").fetch_one(&mut *tx).await?;
    // Double clic : la deuxième demande trouve la saison déjà ouverte et ne fait rien.
    if o.annee == annee + 1 {
        let n: i64 = sqlx::query_scalar("INSERT INTO saison (libelle, annee, base, reduit, fratrie, pass, plancher, cumul_fratrie) SELECT $1, $2, base, reduit, fratrie, pass, plancher, cumul_fratrie FROM saison WHERE id = $3 RETURNING id")
            .bind(format!("{}-{}", o.annee, o.annee + 1)).bind(o.annee).bind(id).fetch_one(&mut *tx).await?;
        sqlx::query("UPDATE reglages SET saison_id = $1").bind(n).execute(&mut *tx).await?;
        journal::ecrire(&mut tx, Some(u.id), "ouverture", "saison", Some(n), json!({"annee": o.annee})).await?;
        tx.commit().await?;
    }
    Ok(aller("/reglages?m=saison"))
}

#[derive(sqlx::FromRow)]
struct Entree {
    le: DateTime<Utc>,
    auteur: Option<String>,
    action: String,
    objet: String,
    cible: Option<String>,
    details: Value,
}
#[derive(Deserialize, Default)]
pub struct Page {
    avant: Option<i64>,
}
pub async fn journal(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Query(p): Query<Page>) -> Resultat {
    const N: i64 = 50;
    let l: Vec<(i64, Entree)> = {
        #[derive(sqlx::FromRow)]
        struct Rangee {
            id: i64,
            #[sqlx(flatten)]
            e: Entree,
        }
        let l: Vec<Rangee> = sqlx::query_as("SELECT j.id, j.le, u.nom AS auteur, j.action, j.objet, j.details,
              CASE WHEN j.objet IN ('personne','sante','licences','documents') THEN (SELECT prenom || ' ' || nom FROM personne WHERE id = j.objet_id)
                   WHEN j.objet = 'utilisateur' THEN (SELECT nom FROM utilisateur WHERE id = j.objet_id) END AS cible
              FROM journal j LEFT JOIN utilisateur u ON u.id = j.auteur_id WHERE ($1::bigint IS NULL OR j.id < $1) ORDER BY j.id DESC LIMIT $2")
            .bind(p.avant).bind(N).fetch_all(&st.db).await?;
        l.into_iter().map(|r| (r.id, r.e)).collect()
    };
    let cadre = Cadre::charger(&st, &u, "journal", None).await?;
    Ok(cadre.page("Journal", html! {
        h1 { "Journal" }
        p.sub { "Qui a fait quoi, et quand. Personne ne peut modifier cette liste." }
        div.g.esp { @for (_, e) in &l { div.r { div {
            strong { (libelle(&e.action, &e.objet)) @if let Some(c) = &e.cible { " : " (c) } }
            small { (e.le.with_timezone(&Local).format("%d/%m/%Y à %H:%M")) ", " (e.auteur.as_deref().unwrap_or("système")) }
            @if let Some(d) = resume(&e.details) { small.dj { (d) } }
        } } } }
        @if l.len() as i64 == N { a.t.esp href={"/journal?avant=" (l[l.len() - 1].0)} { "Voir plus ancien" (ic("suite")) } }
    }).into_response())
}
fn libelle(action: &str, objet: &str) -> String {
    let a = match action {
        "connexion" => return "Connexion".into(),
        "installation" => return "Installation du logiciel".into(),
        "inscription" => return "Inscription".into(),
        "reinscription" => return "Réinscription".into(),
        "mot_de_passe" => return "Mot de passe choisi".into(),
        "invitation" => return "Lien personnel créé".into(),
        "tarifs" => return "Tarifs modifiés".into(),
        "ouverture" => return "Nouvelle saison ouverte".into(),
        "creation" => "Création",
        "modification" => "Modification",
        "validation" => "Validation",
        "retrait" => "Validation retirée",
        "consultation" => "Consultation",
        a => a,
    };
    let o = match objet {
        "personne" => "fiche",
        "utilisateur" => "compte",
        "sante" => "santé",
        "licences" => "licence",
        "documents" => "document médical",
        o => o,
    };
    format!("{a}, {o}")
}
/// Champs changés, sous la forme « ville : Lyon → Sète ».
fn resume(d: &Value) -> Option<String> {
    let t = |v: &Value| match v {
        Value::String(s) if s.is_empty() => "vide".into(),
        Value::String(s) => s.clone(),
        Value::Null => "vide".into(),
        v => v.to_string(),
    };
    let m = d.as_object()?;
    let mut l: Vec<String> = m
        .iter()
        .filter_map(|(k, v)| match v.as_array().map(Vec::as_slice) {
            Some([a, b]) if k == "cotisation" => Some(format!("cotisation : {} → {}", euros(a.as_i64()?), euros(b.as_i64()?))),
            Some([a, b]) => Some(format!("{k} : {} → {}", t(a), t(b))),
            _ => None,
        })
        .collect();
    if let (Some(a), Some(b)) = (m.get("avant"), m.get("apres")) {
        match (a.as_object(), b.as_object()) {
            (Some(a), Some(b)) => l.extend(b.iter().filter(|(k, v)| a.get(*k) != Some(v)).map(|(k, v)| format!("{k} : {} → {}", t(a.get(k).unwrap_or(&Value::Null)), t(v)))),
            _ => l.push(format!("{} → {}", t(a), t(b))),
        }
    }
    (!l.is_empty()).then(|| l.join(" · "))
}

//! Premier lancement : un code affiché dans les journaux du serveur prouve qu'on en est responsable.
use axum::Form;
use axum::extract::State;
use axum::response::{IntoResponse, Redirect, Response};
use chrono::Datelike;
use maud::{Markup, html};
use serde::Deserialize;
use sqlx::PgPool;

use crate::auth::{empreinte, hacher, jeton, mot_de_passe_valable, ouvrir, poser_cookie};
use crate::erreurs::Resultat;
use crate::metier::centimes;
use crate::pages::utilisateurs::email_valable;
use crate::vues::{a_corriger, champ, choix, page_simple};
use crate::{Etat, journal};

/// Nouveau code à chaque démarrage tant que l'installation n'est pas faite.
pub async fn preparer(db: &PgPool) -> anyhow::Result<Option<String>> {
    if installe(db).await? {
        return Ok(None);
    }
    let code = jeton()[..16].to_string();
    sqlx::query("INSERT INTO installation (id, empreinte) VALUES (1,$1) ON CONFLICT (id) DO UPDATE SET empreinte = $1")
        .bind(empreinte(&code))
        .execute(db)
        .await?;
    Ok(Some(code))
}
async fn installe(db: &PgPool) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM reglages)").fetch_one(db).await
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Saisie {
    code: String,
    association: String,
    modele: String,
    lieux: String,
    cotisation: String,
    nom: String,
    email: String,
    mdp: String,
    mdp2: String,
}

fn vue(s: &Saisie, erreur: Option<&str>) -> Markup {
    page_simple("Installation", html! {
        p.sub { "Quelques réponses et votre logiciel est prêt. Tout pourra être modifié ensuite." }
        @if let Some(e) = erreur { p.msg.ko role="alert" { (e) } }
        form method="post" autocomplete="off" {
            div.g { (champ("code", "Code d'installation", &s.code, "text", true)) }
            p.foot { "Il est affiché dans les journaux du serveur au démarrage." }
            h2 { "Association" }
            div.g {
                (champ("association", "Nom", &s.association, "text", true))
                (choix("modele", "Modèle", &s.modele, &[("judo".into(), "Judo".into()), ("autre".into(), "Autre".into())]))
                (champ("lieux", "Lieux", &s.lieux, "text", true))
                (champ("cotisation", "Cotisation (€)", &s.cotisation, "text", true))
            }
            p.foot { "Séparez les lieux par des virgules. Le modèle Judo ajoute les catégories d'âge, les ceintures et les fédérations." }
            h2 { "Votre compte administrateur" }
            div.g {
                (champ("nom", "Nom", &s.nom, "text", true))
                (champ("email", "E-mail", &s.email, "email", true))
                (champ("mdp", "Mot de passe", "", "password", true))
                (champ("mdp2", "Confirmation", "", "password", true))
            }
            p.foot { "Au moins 12 caractères." }
            button.p.esp { "Installer" }
        }
    })
}

pub async fn formulaire(State(st): State<Etat>) -> Resultat {
    if installe(&st.db).await? {
        return Ok(Redirect::to("/").into_response());
    }
    Ok(vue(&Saisie::default(), None).into_response())
}

pub async fn installer(State(st): State<Etat>, Form(s): Form<Saisie>) -> Resultat {
    let refuser = |m: &str| -> Resultat { Ok(a_corriger(vue(&s, Some(m)))) };
    let lieux: Vec<String> = {
        let mut v: Vec<String> = s.lieux.split(',').map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
        v.dedup();
        v
    };
    let Some(base) = centimes(&s.cotisation) else { return refuser("Le montant de la cotisation n'est pas valable.") };
    let Some(email) = email_valable(&s.email) else { return refuser("Cette adresse e-mail n'est pas valable.") };
    if s.association.trim().is_empty() || s.nom.trim().is_empty() || lieux.is_empty() {
        return refuser("Indiquez le nom de l'association, au moins un lieu et votre nom.");
    }
    if let Err(e) = mot_de_passe_valable(&s.mdp, &s.mdp2) {
        return refuser(&e);
    }
    let hache = hacher(s.mdp.clone()).await?;
    let mut tx = st.db.begin().await?;
    // Le verrou empêche deux installations simultanées avec le même code.
    let attendu: Option<String> = sqlx::query_scalar("SELECT empreinte FROM installation WHERE id = 1 FOR UPDATE").fetch_optional(&mut *tx).await?;
    if attendu.as_deref() != Some(empreinte(s.code.trim()).as_str()) {
        return refuser("Le code d'installation n'est pas le bon.");
    }
    creer_association(&mut tx, s.association.trim(), s.modele != "autre", &lieux, base).await?;
    let id: i64 = sqlx::query_scalar("INSERT INTO utilisateur (nom, email, mot_de_passe, role, sante) VALUES ($1,$2,$3,'admin',true) RETURNING id")
        .bind(s.nom.trim())
        .bind(&email)
        .bind(hache)
        .fetch_one(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM installation").execute(&mut *tx).await?;
    journal::ecrire(&mut tx, Some(id), "installation", "reglages", Some(1), serde_json::json!({"association": s.association.trim()})).await?;
    tx.commit().await?;
    let j = ouvrir(&st.db, id).await?;
    let mut r: Response = Redirect::to("/").into_response();
    r.headers_mut().append("set-cookie", poser_cookie(&st, Some(&j)));
    Ok(r)
}

/// Réglages de départ. Les réductions sont à zéro : chaque association saisit les siennes.
pub async fn creer_association(c: &mut sqlx::PgConnection, nom: &str, judo: bool, lieux: &[String], base: i64) -> sqlx::Result<i64> {
    let auj = chrono::Local::now().date_naive();
    let annee = if auj.month() >= 7 { auj.year() } else { auj.year() - 1 };
    let saison: i64 = sqlx::query_scalar("INSERT INTO saison (libelle, annee, base) VALUES ($1,$2,$3) RETURNING id")
        .bind(format!("{annee}-{}", annee + 1))
        .bind(annee)
        .bind(base)
        .fetch_one(&mut *c)
        .await?;
    let (grades, reduits, feds): (&[&str], &[&str], &[&str]) = if judo {
        (&["Blanche", "Jaune", "Orange", "Verte", "Bleue", "Marron", "Noire"], &["Noire"], &["FFJDA", "FFCO"])
    } else {
        (&[], &[], &[])
    };
    sqlx::query("INSERT INTO reglages (id, nom, saison_id, grades, federations) VALUES (1,$1,$2,$3,$4)")
        .bind(nom)
        .bind(saison)
        .bind(grades)
        .bind(feds)
        .execute(&mut *c)
        .await?;
    for l in lieux {
        sqlx::query("INSERT INTO lieu (nom) VALUES ($1) ON CONFLICT DO NOTHING").bind(l).execute(&mut *c).await?;
    }
    let cats: &[(&str, i32, i32, &str, bool)] = if judo {
        &[
            ("Éveil", 0, 5, "Baby", true),
            ("Pré-poussins", 6, 7, "Enfants", false),
            ("Poussins", 8, 9, "Enfants", false),
            ("Benjamins", 10, 11, "Enfants", false),
            ("Minimes", 12, 13, "Ados & Adultes", false),
            ("Cadets", 14, 16, "Ados & Adultes", false),
            ("Juniors", 17, 19, "Ados & Adultes", false),
            ("Séniors", 20, 130, "Ados & Adultes", false),
        ]
    } else {
        &[("Enfants", 0, 11, "Enfants", false), ("Ados", 12, 17, "Ados", false), ("Adultes", 18, 130, "Adultes", false)]
    };
    let mut reduites: Vec<i64> = vec![];
    for (n, a, b, cours, r) in cats {
        let id: i64 = sqlx::query_scalar("INSERT INTO categorie (nom, age_min, age_max, cours) VALUES ($1,$2,$3,$4) RETURNING id").bind(n).bind(a).bind(b).bind(cours).fetch_one(&mut *c).await?;
        if *r {
            reduites.push(id);
        }
    }
    sqlx::query("UPDATE saison SET cat_reduites = $1, grades_reduits = $2 WHERE id = $3").bind(reduites).bind(reduits).bind(saison).execute(&mut *c).await?;
    Ok(saison)
}

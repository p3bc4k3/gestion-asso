use axum::extract::{Extension, State};
use axum::response::IntoResponse;
use maud::html;

use super::adherents::{Contexte, inscrits};
use crate::Etat;
use crate::droits::{Action, Utilisateur};
use crate::erreurs::Resultat;
use crate::vues::{Cadre, ic};

/// Pour la supervision : répond seulement si la base répond.
pub async fn sante_service(State(st): State<Etat>) -> Resultat {
    sqlx::query("SELECT 1").execute(&st.db).await?;
    Ok("ok".into_response())
}

pub async fn accueil(State(st): State<Etat>, Extension(u): Extension<Utilisateur>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let cadre = Cadre::charger(&st, &u, "accueil", None).await?;
    let l = if u.peut(Action::VoirAdherents) { inscrits(&st.db, &c).await? } else { vec![] };
    let anciens: i64 = sqlx::query_scalar("SELECT count(*) FROM personne p WHERE NOT EXISTS (SELECT 1 FROM adhesion a WHERE a.personne_id = p.id AND a.saison_id = $1)").bind(c.saison_id).fetch_one(&st.db).await?;
    let ligne = |href: &str, t: &str, d: &str, n: usize| html! { a.r href=(href) { div { strong { (t) } small { (d) } } span.num { (n) } (ic("suite")) } };
    let n = |f: &dyn Fn(&super::adherents::Adherent) -> bool| l.iter().filter(|a| f(a)).count();
    let modif = u.peut(Action::ModifierAdherents);
    Ok(cadre.page("Accueil", html! {
        h1 { "Bonjour " (u.nom.split_whitespace().next().unwrap_or("")) }
        p.sub { "Saison " (c.saison) }
        @if u.peut(Action::VoirAdherents) {
            div.k.esp {
                a href="/adherents" { b { (l.len()) } "adhérent" @if l.len() > 1 { "s" } }
                a href="/adherents?dossier=complet" { b { (n(&|a| a.complet())) } "dossiers complets" }
            }
            h2 { "À faire" }
            div.g {
                (ligne("/adherents?dossier=incomplet", "Dossiers à compléter", "Certificat ou règlement manquant", n(&|a| !a.complet())))
                @if modif {
                    (ligne("/validations/licences", "Licences à valider", if c.federations.is_empty() { "Pour la saison" } else { "Par fédération" }, n(&|a| a.licence.is_none())))
                    (ligne("/validations/documents", "Certificats manquants", "Certificat ou attestation", n(&|a| a.doc_type.is_none())))
                    (ligne("/reinscriptions", "Anciens à réinscrire", "Informations déjà connues", anciens as usize))
                }
            }
        } @else {
            div.g.esp { p.empty { "L'appel des présences arrivera ici dans une prochaine version." } }
        }
    }).into_response())
}

pub async fn plus(State(st): State<Etat>, Extension(u): Extension<Utilisateur>) -> Resultat {
    let cadre = Cadre::charger(&st, &u, "plus", None).await?;
    Ok(cadre.page("Plus", html! {
        h1 { "Plus" }
        div.g.esp {
            @for (h, i, t, a) in [("/reinscriptions", "revenir", "Réinscriptions", Action::ModifierAdherents), ("/utilisateurs", "cle", "Comptes", Action::Administrer), ("/reglages", "reglages", "Réglages", Action::Administrer), ("/journal", "journal", "Journal", Action::Administrer)] {
                @if u.peut(a) { a.r href=(h) { span.bl { (ic(i)) } div { strong { (t) } } (ic("suite")) } }
            }
            div.r { div { strong { (u.nom) } small { (u.email) ", " (u.role.libelle()) } } }
        }
        form.esp method="post" action="/deconnexion" { button.t.ko { "Se déconnecter" } }
    }).into_response())
}

use axum::extract::{Extension, Path, State};
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use maud::{Markup, html};
use serde::Deserialize;

use crate::auth::{self, Connexion, Session, empreinte, hacher, mot_de_passe_valable, ouvrir, poser_cookie};
use crate::erreurs::Resultat;
use crate::vues::{a_corriger, page_simple};
use crate::{Etat, journal};

fn vue(email: &str, erreur: Option<&str>) -> Markup {
    page_simple("Connexion", html! {
        @if let Some(e) = erreur { p.msg.ko role="alert" { (e) } }
        form method="post" {
            div.g {
                label.f { span { "E-mail" } input id="c-email" name="email" type="email" value=(email) required autocomplete="username" autofocus; }
                label.f { span { "Mot de passe" } input id="c-mdp" name="mdp" type="password" required autocomplete="current-password"; }
            }
            button.p.esp { "Se connecter" }
        }
        p.foot { "Mot de passe oublié ? Demandez un nouveau lien à un administrateur." }
    })
}
pub async fn formulaire(State(st): State<Etat>) -> Resultat {
    let pret: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM reglages)").fetch_one(&st.db).await?;
    Ok(if pret { vue("", None).into_response() } else { Redirect::to("/installation").into_response() })
}

#[derive(Deserialize)]
pub struct Entree {
    email: String,
    mdp: String,
}
pub async fn entrer(State(st): State<Etat>, Form(e): Form<Entree>) -> Resultat {
    Ok(match auth::connecter(&st.db, &e.email, e.mdp).await? {
        Connexion::Ouverte(j) => entrer_avec(&st, &j),
        Connexion::Refusee => a_corriger(vue(&e.email, Some("E-mail ou mot de passe incorrect."))),
        Connexion::TropDEssais => a_corriger(vue(&e.email, Some("Trop d'essais. Réessayez dans 15 minutes."))),
    })
}
fn entrer_avec(st: &Etat, j: &str) -> Response {
    let mut r = Redirect::to("/").into_response();
    r.headers_mut().append("set-cookie", poser_cookie(st, Some(j)));
    r
}
pub async fn sortir(State(st): State<Etat>, Extension(s): Extension<Session>) -> Resultat {
    sqlx::query("DELETE FROM session WHERE empreinte = $1").bind(&s.0).execute(&st.db).await?;
    let mut r = Redirect::to("/connexion").into_response();
    r.headers_mut().append("set-cookie", poser_cookie(&st, None));
    Ok(r)
}

fn vue_invitation(nom: &str, erreur: Option<&str>) -> Markup {
    page_simple("Bienvenue", html! {
        p.sub { (nom) ", choisissez votre mot de passe." }
        @if let Some(e) = erreur { p.msg.ko role="alert" { (e) } }
        form method="post" {
            div.g {
                label.f { span { "Mot de passe" } input id="c-mdp" name="mdp" type="password" required autocomplete="new-password"; }
                label.f { span { "Confirmation" } input id="c-mdp2" name="mdp2" type="password" required autocomplete="new-password"; }
            }
            p.foot { "Au moins 12 caractères." }
            button.p.esp { "Continuer" }
        }
    })
}
fn lien_perime() -> Response {
    (axum::http::StatusCode::GONE, page_simple("Lien expiré", html! {
        p.sub { "Ce lien a déjà servi ou n'est plus valable. Demandez-en un nouveau à un administrateur." }
    })).into_response()
}
const INVITE: &str = "SELECT u.id, u.nom FROM invitation i JOIN utilisateur u ON u.id = i.utilisateur_id WHERE i.empreinte = $1 AND i.expire_le > now() AND u.actif";

pub async fn invitation(State(st): State<Etat>, Path(j): Path<String>) -> Resultat {
    let u: Option<(i64, String)> = sqlx::query_as(INVITE).bind(empreinte(&j)).fetch_optional(&st.db).await?;
    Ok(u.map_or_else(lien_perime, |u| vue_invitation(&u.1, None).into_response()))
}
#[derive(Deserialize)]
pub struct Choix {
    mdp: String,
    mdp2: String,
}
pub async fn accepter(State(st): State<Etat>, Path(j): Path<String>, Form(c): Form<Choix>) -> Resultat {
    let e = empreinte(&j);
    let u: Option<(i64, String)> = sqlx::query_as(INVITE).bind(&e).fetch_optional(&st.db).await?;
    let Some((id, nom)) = u else { return Ok(lien_perime()) };
    if let Err(m) = mot_de_passe_valable(&c.mdp, &c.mdp2) {
        return Ok(a_corriger(vue_invitation(&nom, Some(&m))));
    }
    let h = hacher(c.mdp).await?;
    let mut tx = st.db.begin().await?;
    // Usage unique : si deux envois arrivent ensemble, un seul supprime la ligne.
    if sqlx::query("DELETE FROM invitation WHERE empreinte = $1").bind(&e).execute(&mut *tx).await?.rows_affected() == 0 {
        return Ok(lien_perime());
    }
    sqlx::query("UPDATE utilisateur SET mot_de_passe = $1 WHERE id = $2").bind(h).bind(id).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM session WHERE utilisateur_id = $1").bind(id).execute(&mut *tx).await?;
    journal::ecrire(&mut tx, Some(id), "mot_de_passe", "utilisateur", Some(id), serde_json::json!({})).await?;
    tx.commit().await?;
    Ok(entrer_avec(&st, &ouvrir(&st.db, id).await?))
}

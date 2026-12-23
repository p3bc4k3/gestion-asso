pub mod auth;
pub mod demo;
pub mod droits;
pub mod erreurs;
pub mod journal;
pub mod metier;
pub mod pages;
pub mod vues;

use axum::routing::{get, post};
use axum::{Router, middleware};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;

#[derive(Clone)]
pub struct Etat {
    pub db: PgPool,
    /// Cookies réservés au HTTPS. Désactivable seulement pour un essai local.
    pub cookie_sur: bool,
}

/// Met la base à jour, puis ouvre les connexions de l'application avec un compte restreint :
/// il ne peut ni modifier le journal, ni changer la structure de la base.
pub async fn ouvrir_base(url: &str) -> anyhow::Result<PgPool> {
    let proprio = PgPoolOptions::new().max_connections(1).connect(url).await?;
    sqlx::migrate!().run(&proprio).await?;
    proprio.close().await;
    Ok(PgPoolOptions::new()
        .max_connections(8)
        .after_connect(|c, _| {
            Box::pin(async move {
                sqlx::query("SET ROLE gestion_asso_app").execute(c).await?;
                Ok(())
            })
        })
        .connect(url)
        .await?)
}

pub fn application(st: Etat) -> Router {
    use pages::*;
    Router::new()
        .route("/sante-service", get(accueil::sante_service))
        .route("/static/{fichier}", get(vues::statique))
        .route("/installation", get(installation::formulaire).post(installation::installer))
        .route("/connexion", get(connexion::formulaire).post(connexion::entrer))
        .route("/invitation/{jeton}", get(connexion::invitation).post(connexion::accepter))
        .route("/deconnexion", post(connexion::sortir))
        .route("/", get(accueil::accueil))
        .route("/plus", get(accueil::plus))
        .route("/adherents", get(adherents::liste))
        .route("/adherents/filtres", get(adherents::filtres))
        .route("/adherents/nouveau", get(saisie::nouveau).post(saisie::creer))
        .route("/adherents/{id}", get(adherents::fiche))
        .route("/adherents/{id}/modifier", get(saisie::modifier).post(saisie::enregistrer))
        .route("/adherents/{id}/sante", get(adherents::sante).post(adherents::enregistrer_sante))
        .route("/adherents/{id}/validation/{genre}", get(validations::une))
        .route("/adherents/{id}/reinscrire", get(saisie::reinscrire).post(saisie::enregistrer_reinscription))
        .route("/reinscriptions", get(saisie::reinscriptions))
        .route("/validations/{genre}", get(validations::liste).post(validations::valider))
        .route("/validations/{genre}/confirmer", get(validations::confirmer))
        .route("/validations/{genre}/retirer", post(validations::retirer))
        .route("/utilisateurs", get(utilisateurs::liste))
        .route("/utilisateurs/nouveau", get(utilisateurs::nouveau).post(utilisateurs::creer))
        .route("/utilisateurs/{id}", get(utilisateurs::fiche).post(utilisateurs::enregistrer))
        .route("/utilisateurs/{id}/invitation", post(utilisateurs::inviter))
        .route("/journal", get(reglages::journal))
        .route("/reglages", get(reglages::voir))
        .route("/reglages/tarifs", get(reglages::tarifs).post(reglages::enregistrer_tarifs))
        .route("/reglages/lieu", get(reglages::lieu).post(reglages::ajouter_lieu))
        .route("/reglages/saison", get(reglages::saison).post(reglages::ouvrir_saison))
        .route_layer(middleware::from_fn_with_state(st.clone(), auth::garde))
        .fallback(|| async { erreurs::Erreur::Introuvable })
        .layer(middleware::from_fn(auth::entetes))
        .with_state(st)
}

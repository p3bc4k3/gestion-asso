pub mod auth;
pub mod configuration;
pub mod courrier;
pub mod demo;
pub mod double;
pub mod droits;
pub mod erreurs;
pub mod graphiques;
pub mod journal;
mod largeurs;
pub mod metier;
pub mod pages;
pub mod pdf;
pub mod vues;

use axum::extract::DefaultBodyLimit;
use axum::routing::{get, post};
use axum::{Router, middleware};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;

#[derive(Clone)]
pub struct Etat {
    pub db: PgPool,
    /// Cookies réservés au HTTPS. Désactivable seulement pour un essai local.
    pub cookie_sur: bool,
    /// Double authentification obligatoire pour les administrateurs et le trésorier.
    pub double_auth: bool,
    pub courrier: std::sync::Arc<courrier::Courrier>,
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
        .route("/connexion/code", get(securite::demander).post(securite::verifier))
        .route("/securite", get(securite::voir).post(securite::activer))
        .route("/securite/codes", post(securite::nouveaux_codes))
        .route("/securite/desactiver", post(securite::desactiver))
        .route("/utilisateurs/{id}/double", post(utilisateurs::retirer_double))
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
        .route("/adherents/calcul", post(saisie::calcul))
        .route("/adherents/{id}/recalculer", post(saisie::recalculer_un))
        .route("/adherents/{id}/montant", get(saisie::montant).post(saisie::ajuster))
        .route("/adherents/{id}/paiement", get(paiements::nouveau).post(paiements::enregistrer))
        .route("/adherents/{id}/paiement/apercu", post(paiements::apercu))
        .route("/paiements", get(paiements::liste))
        .route("/paiements/{id}", get(paiements::detail))
        .route("/paiements/{id}/annuler", post(paiements::annuler))
        .route("/paiements/{id}/mois", post(paiements::changer_mois))
        .route("/paiements/{id}/rejeter", post(paiements::rejeter))
        .route("/cheques", get(cheques::liste))
        .route("/cheques/deposer", get(cheques::confirmer).post(cheques::deposer))
        .route("/cheques/encaisser/{id}", post(cheques::encaisser))
        .route("/factures", get(factures::liste).post(factures::creer))
        .route("/factures/nouvelle", get(factures::nouvelle))
        .route("/factures/{id}", get(factures::voir))
        .route("/factures/{id}/pdf", get(factures::pdf))
        .route("/factures/{id}/avoir", get(factures::demander_avoir).post(factures::avoir))
        .route("/image/{id}", get(factures::image))
        .route("/reglages/facture", get(reglages::modele).post(reglages::enregistrer_modele))
        .route("/reglages/association", get(reglages::association).post(reglages::enregistrer_association))
        .route("/rappels", get(rappels::liste).post(rappels::envoyer))
        .route("/rappels/message", get(rappels::message))
        .route("/rappels/apercu", post(rappels::apercu))
        .route("/courriels", get(rappels::courriels))
        .route("/courriels/{id}", get(rappels::courriel))
        .route("/courriels/{id}/renvoyer", post(rappels::renvoyer))
        .route("/factures/{id}/courriel", get(factures::courriel).post(factures::envoyer_courriel))
        .route("/reglages/courriel", post(reglages::tester_courriel).get(reglages::courriel))
        .route("/adherents/{id}/caution", get(cautions::nouvelle).post(cautions::creer))
        .route("/cautions/{id}", get(cautions::detail))
        .route("/cautions/{id}/rendre", post(cautions::rendre))
        .route("/cautions/{id}/mois", post(cautions::changer_mois))
        .route("/cautions/{id}/annuler", post(cautions::annuler))
        .route("/cautions/{id}/encaisser", post(cautions::encaisser))
        .route("/cautions/{id}/rembourser", post(cautions::rembourser))
        .route("/statistiques", get(statistiques::voir))
        .route("/exports", get(statistiques::exports).post(statistiques::exporter))
        .route("/statistiques/graphique", get(statistiques::composer).post(statistiques::enregistrer))
        .route("/statistiques/ordre", post(statistiques::ordonner))
        .route("/statistiques/pdf", get(statistiques::pdf))
        .route("/presences", get(presences::voir).post(presences::pointer))
        .route("/presences/chercher", get(presences::chercher))
        .route("/presences/invite", post(presences::invite))
        .route("/presences/contact/{id}", get(presences::contact))
        .route("/reglages/creneau", get(presences::creneau).post(presences::enregistrer_creneau))
        .route("/inscription", get(inscriptions::page).post(inscriptions::envoyer))
        .route("/inscription/membre", get(inscriptions::membre))
        .route("/inscription/tarif", post(inscriptions::tarif))
        .route("/demandes", get(inscriptions::demandes))
        .route("/demandes/{id}", get(inscriptions::demande))
        .route("/demandes/{id}/accepter", post(inscriptions::accepter))
        .route("/demandes/{id}/refuser", post(inscriptions::refuser))
        .route("/reglages/inscription", get(inscriptions::reglage).post(inscriptions::enregistrer_reglage))
        .route("/depot/{jeton}", get(documents::page).post(documents::deposer).layer(DefaultBodyLimit::max(documents::ENVOI_MAX)))
        .route("/certificat", get(documents::page_certificat).post(documents::deposer_certificat).layer(DefaultBodyLimit::max(documents::ENVOI_MAX)))
        .route("/inscription/quitter", get(inscriptions::quitter))
        .route("/documents/{id}/rattacher", get(documents::rattacher).post(documents::enregistrer_rattachement))
        .route("/documents/{id}", get(documents::ouvrir))
        .route("/documents/{id}/voir", get(documents::voir))
        .route("/documents/{id}/supprimer", post(documents::supprimer))
        .route("/adherents/{id}/documents", get(documents::verifier).post(documents::accepter))
        .route("/adherents/{id}/documents/refuser", post(documents::refuser))
        .route("/adherents/{id}/document", get(documents::ajout).post(documents::ajouter).layer(DefaultBodyLimit::max(documents::ENVOI_MAX)))
        .route("/adherents/{id}/lien", post(documents::lien))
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
        .layer(middleware::from_fn_with_state(st.clone(), auth::entetes))
        .with_state(st)
}

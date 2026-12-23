use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

#[derive(Debug)]
pub enum Erreur {
    Introuvable,
    Interdit,
    Interne(anyhow::Error),
}
impl<E: Into<anyhow::Error>> From<E> for Erreur {
    fn from(e: E) -> Self {
        Erreur::Interne(e.into())
    }
}
impl IntoResponse for Erreur {
    fn into_response(self) -> Response {
        let (code, titre, texte) = match self {
            Erreur::Introuvable => (StatusCode::NOT_FOUND, "Page introuvable", "Cette page n'existe pas ou n'existe plus."),
            Erreur::Interdit => (StatusCode::FORBIDDEN, "Accès refusé", "Votre compte ne permet pas cette action."),
            Erreur::Interne(e) => {
                tracing::error!("{e:#}");
                (StatusCode::INTERNAL_SERVER_ERROR, "Une erreur est survenue", "Rien n'a été enregistré. Réessayez dans un instant.")
            }
        };
        (code, crate::vues::page_simple(titre, maud::html! {
            p.sub { (texte) }
            a.p.esp href="/" { "Retour à l'accueil" }
        })).into_response()
    }
}
pub type Resultat<T = Response> = Result<T, Erreur>;

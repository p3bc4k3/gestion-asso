//! Habillage commun des pages.
use axum::extract::Path;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use maud::{DOCTYPE, Markup, PreEscaped, html};

use crate::droits::{Action, Utilisateur};
use crate::erreurs::{Erreur, Resultat};
use crate::Etat;

pub async fn statique(Path(f): Path<String>) -> Resultat {
    let (t, c): (&str, &'static [u8]) = match f.as_str() {
        "app.css" => ("text/css; charset=utf-8", include_bytes!("../static/app.css")),
        "app.js" => ("text/javascript; charset=utf-8", include_bytes!("../static/app.js")),
        "integrer.js" => ("text/javascript; charset=utf-8", include_bytes!("../static/integrer.js")),
        "theme.js" => ("text/javascript; charset=utf-8", include_bytes!("../static/theme.js")),
        "htmx.min.js" => ("text/javascript; charset=utf-8", include_bytes!("../static/htmx.min.js")),
        "icone.svg" => ("image/svg+xml", include_bytes!("../static/icone.svg")),
        "app.webmanifest" => ("application/manifest+json", include_bytes!("../static/app.webmanifest")),
        _ => return Err(Erreur::Introuvable),
    };
    Ok(([(header::CONTENT_TYPE, t)], c).into_response())
}

pub fn ic(n: &str) -> Markup {
    let d = match n {
        "accueil" => r#"<path d="M3 11l9-8 9 8v10h-6v-6H9v6H3z"/>"#,
        "gens" => r#"<circle cx="9" cy="8" r="4"/><path d="M2 21c0-4 3-7 7-7s7 3 7 7M16 4a4 4 0 010 8M18 14.5c2.5.8 4 3 4 6.5"/>"#,
        "licence" => r#"<circle cx="12" cy="9" r="6"/><path d="M8.5 14L7 22l5-3 5 3-1.5-8"/>"#,
        "plus" => r#"<circle cx="5" cy="12" r="1.5"/><circle cx="12" cy="12" r="1.5"/><circle cx="19" cy="12" r="1.5"/>"#,
        "retour" => r#"<path d="M15 5l-7 7 7 7"/>"#,
        "suite" => r#"<path d="M9 5l7 7-7 7"/>"#,
        "chercher" => r#"<circle cx="11" cy="11" r="7"/><path d="M16.5 16.5L21 21"/>"#,
        "tri" => r#"<path d="M7 4v16M3.5 16.5L7 20l3.5-3.5M17 20V4M13.5 7.5L17 4l3.5 3.5"/>"#,
        "filtre" => r#"<path d="M4 7h16M7 12h10M10 17h4"/>"#,
        "ok" => r#"<path d="M5 12.5l4.5 4.5L19 7.5"/>"#,
        "tel" => r#"<path d="M5 3h4l2 5-2.5 1.5a11 11 0 006 6L16 13l5 2v4a2 2 0 01-2 2A16 16 0 013 5a2 2 0 012-2z"/>"#,
        "fiche" => r#"<rect x="4" y="3" width="16" height="18" rx="3"/><circle cx="12" cy="10" r="2.5"/><path d="M8 17c.5-2 2-3 4-3s3.5 1 4 3"/>"#,
        "suivant" => r#"<path d="M9 5l7 7-7 7"/>"#,
        "presences" => r#"<rect x="3" y="5" width="18" height="16" rx="3"/><path d="M3 10h18M8 3v4M16 3v4M9 15.5l2 2 4-4"/>"#,
        "cheques" => r#"<rect x="2" y="5" width="20" height="14" rx="2.5"/><path d="M6 10h7M6 14h4M15 14.5l1.5-1.5 1.5 1.5"/>"#,
        "facture" => r#"<path d="M6 3h9l4 4v14H6z"/><path d="M14 3v5h5M9 13h7M9 17h5"/>"#,
        "cloche" => r#"<path d="M6 16V11a6 6 0 0112 0v5l2 2H4zM10 21h4"/>"#,
        "stats" => r#"<path d="M5 20V11M12 20V4M19 20v-6"/>"#,
        "export" => r#"<path d="M12 15V3M8 7l4-4 4 4M5 12v8h14v-8"/>"#,
        "crayon" => r#"<path d="M4 20l1-5L16 4l4 4L9 19z"/>"#,
        "ajouter" => r#"<path d="M12 5v14M5 12h14"/>"#,
        "reglages" => r#"<circle cx="12" cy="12" r="3"/><path d="M12 2v3M12 19v3M2 12h3M19 12h3M5 5l2 2M17 17l2 2M19 5l-2 2M7 17l-2 2"/>"#,
        "cle" => r#"<circle cx="8" cy="15" r="5"/><path d="M12 11l9-9M17 6l3 3"/>"#,
        "journal" => r#"<path d="M6 3h9l4 4v14H6zM9 12h7M9 16h7"/>"#,
        "revenir" => r#"<path d="M4 12a8 8 0 108-8H7M10 1L7 4l3 3"/>"#,
        _ => "",
    };
    html! { svg viewBox="0 0 24 24" aria-hidden="true" class=[(n == "suite").then_some("ch")] { (PreEscaped(d)) } }
}

fn tete(titre: &str) -> Markup {
    html! {
        head {
            meta charset="utf-8";
            meta name="viewport" content="width=device-width,initial-scale=1";
            meta name="htmx-config" content=r#"{"includeIndicatorStyles":false,"allowEval":false,"historyCacheSize":0,"responseHandling":[{"code":"204","swap":false},{"code":"[23]..","swap":true},{"code":"422","swap":true},{"code":"[45]..","swap":false,"error":true}]}"#;
            title { (titre) }
            script src="/static/theme.js" {}
            link rel="stylesheet" href="/static/app.css";
            link rel="icon" href="/static/icone.svg";
            link rel="manifest" href="/static/app.webmanifest";
            script src="/static/htmx.min.js" defer {}
            script src="/static/app.js" defer {}
        }
    }
}

/// Clair, sombre ou comme l'appareil. Le choix reste sur cet appareil (theme.js).
pub fn choix_theme(place: &str) -> Markup {
    html! { fieldset.seg.theme { legend.cache { "Apparence" }
        @for (v, t) in [("light", "Clair"), ("dark", "Sombre"), ("", "Auto")] { label { input type="radio" name={"theme-" (place)} value=(v) data-choix-theme="" checked[v.is_empty()]; span { (t) } } }
    } }
}

/// Page sans menu : connexion, installation, erreurs.
pub fn page_simple(titre: &str, contenu: Markup) -> Markup {
    html! { (DOCTYPE) html lang="fr" { (tete(titre)) body.seul { main { h1 { (titre) } (contenu) } } } }
}

/// Les messages viennent d'une liste fixe : l'adresse ne peut pas injecter de texte.
fn message(code: &str) -> Option<&'static str> {
    Some(match code {
        "cree" => "Adhérent enregistré",
        "modifie" => "Fiche enregistrée",
        "reinscrit" => "Réinscription enregistrée",
        "licence" => "Licence enregistrée",
        "licences" => "Licences validées",
        "document" => "Document enregistré",
        "documents" => "Documents marqués reçus",
        "doc_rattache" => "Document rattaché à la fiche",
        "doc_refuse" => "Document refusé et effacé",
        "doc_efface" => "Fichier effacé",
        "ajuste" => "Montant dû enregistré",
        "retire" => "Validation retirée",
        "sante" => "Informations de santé enregistrées",
        "compte" => "Compte enregistré",
        "double" => "Double authentification réinitialisée",
        "tarifs" => "Tarifs enregistrés",
        "lieu" => "Lieu ajouté",
        "facture" => "Facture créée",
        "avoir" => "Avoir créé",
        "association" => "Coordonnées enregistrées",
        "prochaine" => "Tarifs de la prochaine saison enregistrés",
        "courriel" => "Test envoyé : vérifiez la boîte de réception",
        "courriels" => "Envoi lancé",
        "caution" => "Caution enregistrée",
        "paye" => "Paiement enregistré",
        "annule" => "Paiement annulé",
        "rejete" => "Chèque marqué rejeté",
        "mois" => "Mois de dépôt changé",
        "recalcule" => "Montant recalculé",
        "depot" => "Dépôt enregistré",
        "encaisse" => "Chèques encaissés",
        "creneau" => "Planning enregistré",
        "acceptee" => "Inscription enregistrée",
        "refusee" => "Demande refusée et effacée",
        "formulaire" => "Formulaire enregistré",
        "saison" => "Nouvelle saison ouverte",
        _ => return None,
    })
}

#[derive(serde::Deserialize, Default)]
pub struct Msg {
    pub m: Option<String>,
}

pub struct Cadre<'a> {
    pub u: &'a Utilisateur,
    pub association: String,
    pub section: &'static str,
    pub m: Option<String>,
}
impl<'a> Cadre<'a> {
    pub async fn charger(st: &Etat, u: &'a Utilisateur, section: &'static str, m: Option<String>) -> anyhow::Result<Cadre<'a>> {
        let association = sqlx::query_scalar("SELECT nom FROM reglages").fetch_one(&st.db).await?;
        Ok(Cadre { u, association, section, m })
    }
    pub fn page(self, titre: &str, contenu: Markup) -> Markup {
        let lien = |cle: &str, href: &str, icone: &str, t: &str, classe: &str, a: Action| {
            // Cinq entrées, les mêmes sur téléphone et ordinateur. Le reste est rangé dans « Plus ».
            let ici = cle == match self.section {
                "accueil" | "adherents" | "presences" | "paiements" => self.section,
                "cheques" | "factures" | "rappels" => "paiements",
                _ => "plus",
            };
            html! { @if self.u.peut(a) { a class=(classe) href=(href) aria-current=[ici.then_some("page")] { (ic(icone)) (t) } } }
        };
        html! {
            (DOCTYPE)
            html lang="fr" {
                (tete(&format!("{titre} · {}", self.association)))
                body {
                    nav aria-label="Navigation principale" {
                        b { (self.association) }
                        (lien("accueil", "/", "accueil", "Accueil", "", Action::Compte))
                        (lien("adherents", "/adherents", "gens", "Adhérents", "", Action::VoirAdherents))
                        (lien("paiements", "/paiements", "cheques", "Paiements", "", Action::VoirAdherents))
                        (lien("presences", "/presences", "presences", "Présences", "", Action::Presences))
                        (lien("plus", "/plus", "plus", "Plus", "", Action::Compte))
                        div.d.apparence { (choix_theme("menu")) }
                        form.d.sortie method="post" action="/deconnexion" { button { "Se déconnecter" } }
                    }
                    main { (contenu) }
                    dialog #dlg aria-labelledby="dt" {}
                    div #toast role="status" class=[self.m.as_deref().and_then(message).map(|_| "on")] { (self.m.as_deref().and_then(message).unwrap_or("")) }
                }
            }
        }
    }
}

/// Contenu d'une feuille qui monte du bas. `action` = adresse où envoyer le formulaire.
pub fn feuille(titre: &str, action: Option<&str>, erreur: Option<&str>, contenu: Markup) -> Markup {
    html! {
        form #fm hx-post=[action] hx-target="#dlg" autocomplete="off" {
            div.hd { button.t type="button" data-fermer="" { (if action.is_some() { "Annuler" } else { "Fermer" }) } strong #dt { (titre) } span {} }
            @if let Some(e) = erreur { p.msg.ko role="alert" { (e) } }
            (contenu)
        }
    }
}

/// Après un enregistrement depuis une feuille.
pub fn aller(chemin: &str) -> Response {
    ([("hx-redirect", chemin.to_string())], "").into_response()
}
pub fn a_corriger(m: Markup) -> Response {
    (axum::http::StatusCode::UNPROCESSABLE_ENTITY, m).into_response()
}

pub fn champ(nom: &str, libelle: &str, valeur: &str, genre: &str, requis: bool) -> Markup {
    html! { label.f { span { (libelle) } input id={"c-" (nom)} name=(nom) value=(valeur) type=(genre) required[requis] autocomplete="off"; } }
}
pub fn choix(nom: &str, libelle: &str, valeur: &str, options: &[(String, String)]) -> Markup {
    html! { label.f { span { (libelle) } select id={"c-" (nom)} name=(nom) { @for (v, t) in options { option value=(v) selected[v == valeur] { (t) } } } } }
}
pub fn coche(nom: &str, libelle: &str, oui: bool, requis: bool) -> Markup {
    html! { label.f { span { (libelle) } input type="checkbox" id={"c-" (nom)} name=(nom) value="1" checked[oui] required[requis]; } }
}
pub fn info(k: &str, v: Markup) -> Markup {
    html! { div.r { div.sub { (k) } span.v { @if v.0.is_empty() { span.sub { "Non renseigné" } } @else { (v) } } } }
}
pub fn retour(href: &str, t: &str) -> Markup {
    html! { a.t.ret href=(href) { (ic("retour")) (t) } }
}
pub fn initiales(p: &str, n: &str) -> Markup {
    let i: String = p.chars().take(1).chain(n.chars().take(1)).collect::<String>().to_uppercase();
    html! { span.av aria-hidden="true" { (i) } }
}
pub fn date(d: chrono::NaiveDate) -> String {
    d.format("%d/%m/%Y").to_string()
}

/// Après une action faite depuis une feuille : revenir à la liste d'où l'on vient, sinon à `defaut`.
pub fn revenir(h: &axum::http::HeaderMap, defaut: &str, m: &str) -> Response {
    let vient = h.get("hx-current-url").and_then(|v| v.to_str().ok()).and_then(|u| u.split_once("://")).and_then(|(_, u)| u.find('/').map(|i| &u[i..])).unwrap_or("");
    match vient.split(['?', '#']).next() {
        Some(p @ ("/paiements" | "/cheques")) => aller(&format!("{p}?m={m}")),
        _ => aller(&format!("{defaut}{}m={m}", if defaut.contains('?') { "&" } else { "?" })),
    }
}

//! Chiffres de la saison en cours, et export de la liste des adhérents.
use axum::extract::{Extension, State};
use axum::http::header;
use axum::response::IntoResponse;
use axum_extra::extract::{Form, Query};
use maud::{Markup, html};
use serde::Deserialize;
use serde_json::json;

use super::adherents::{Adherent, Contexte, Filtre, auj, inscrits};
use super::paiements::MODES;
use super::presences::planning;
use crate::droits::Utilisateur;
use crate::erreurs::Resultat;
use crate::metier::{JOURS, age, euros};
use crate::pdf::Document;
use crate::vues::{Cadre, date};
use crate::{Etat, journal};

fn barre(titre: &str, texte: &str, part: i64, total: i64) -> Markup {
    html! { div.b { p { span { (titre) } span.num { (texte) } } progress max=(total.max(1)) value=(part.clamp(0, total.max(1))) aria-label=(titre) {} } }
}
fn pourcent(a: i64, b: i64) -> String {
    if b > 0 { format!("{} %", (a * 100 + b / 2) / b) } else { "0 %".into() }
}
pub async fn voir(State(st): State<Etat>, Extension(u): Extension<Utilisateur>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let l = inscrits(&st.db, &c).await?;
    let n = l.len() as i64;
    let compte = |f: &dyn Fn(&Adherent) -> bool| l.iter().filter(|a| f(a)).count() as i64;
    let groupe = |t: &str, v: Vec<(String, i64)>| html! { h2 { (t) } div.g { @for (k, x) in v.iter().filter(|x| x.1 > 0) { (barre(k, &format!("{x} ({})", pourcent(*x, n)), *x, n)) } } };
    let (du, paye): (i64, i64) = (l.iter().map(|a| a.du).sum(), l.iter().map(|a| a.paye).sum());
    let reste: i64 = l.iter().map(|a| a.reste().max(0)).sum();
    let modes: Vec<(String, String, i64)> = sqlx::query_as("SELECT mode, etat, sum(centimes)::bigint FROM reglement WHERE saison_id = $1 AND etat NOT IN ('annule','rejete') GROUP BY 1, 2").bind(c.saison_id).fetch_all(&st.db).await?;
    let attente: i64 = modes.iter().filter(|m| m.1 == "recu").map(|m| m.2).sum();
    let seances: Vec<(i64, i64, i64)> = sqlx::query_as("SELECT s.creneau_id, count(*), sum((SELECT count(*) FROM presence p WHERE p.seance_id = s.id) + (SELECT count(*) FROM invite i WHERE i.seance_id = s.id))::bigint
        FROM seance s WHERE s.le >= make_date($1, 7, 1) AND (EXISTS (SELECT 1 FROM presence p WHERE p.seance_id = s.id) OR EXISTS (SELECT 1 FROM invite i WHERE i.seance_id = s.id)) GROUP BY 1").bind(c.annee).fetch_all(&st.db).await?;
    let plan = planning(&st.db).await?;
    let max = seances.iter().map(|s| s.2 * 10 / s.1).max().unwrap_or(0);
    let recents: Vec<i64> = sqlx::query_scalar("SELECT DISTINCT p.personne_id FROM presence p JOIN seance s ON s.id = p.seance_id WHERE s.le >= current_date - 21").fetch_all(&st.db).await?;
    let mut absents: Vec<&Adherent> = if seances.is_empty() { vec![] } else { l.iter().filter(|a| !recents.contains(&a.id)).collect() };
    absents.sort_by_key(|a| a.cle());
    let cadre = Cadre::charger(&st, &u, "statistiques", None).await?;
    Ok(cadre.page("Statistiques", html! {
        h1 { "Statistiques" }
        p.sub { "Saison " (c.saison) }
        div.k.esp {
            a href="/adherents" { b { (n) } "adhérent" @if n > 1 { "s" } }
            a href="/adherents?paiement=reste" { b { (euros(reste)) } "reste à recevoir" }
        }
        (groupe("Par cours", c.cours().iter().map(|k| (k.to_string(), compte(&|a| c.categorie(a.naissance).is_some_and(|x| x.cours == *k)))).collect()))
        (groupe("Par lieu", c.lieux.iter().map(|k| (k.1.clone(), compte(&|a| a.lieu_id == Some(k.0)))).collect()))
        (groupe("Par sexe", [("F", "Féminin"), ("M", "Masculin"), ("", "Non renseigné")].iter().map(|k| (k.1.to_string(), compte(&|a| a.sexe == k.0))).collect()))
        h2 { "Paiements" }
        div.g {
            (barre("Reçu", &format!("{} sur {}", euros(paye), euros(du)), paye, du))
            (barre("Dont chèques à déposer", &euros(attente), attente, paye))
            @for (k, t) in MODES { @let m: i64 = modes.iter().filter(|m| m.0 == k).map(|m| m.2).sum(); @if m > 0 { div.r { div { (t) } span.num { (euros(m)) } } } }
        }
        h2 { "Dossiers" }
        div.g {
            @let (li, d, co) = (compte(&|a| a.licence.is_some()), compte(&|a| a.doc_type.is_some()), compte(&|a| a.complet()));
            (barre("Licences validées", &format!("{li} sur {n}"), li, n)) (barre("Certificats reçus", &format!("{d} sur {n}"), d, n)) (barre("Dossiers complets", &format!("{co} sur {n}"), co, n))
            @for f in c.licences() { @let x = compte(&|a| a.licence.as_deref() == Some(&f)); @if x > 0 { div.r { div { "Licences " (f) } span.num { (x) } } } }
        }
        h2 { "Présences, moyenne par cours" }
        div.g {
            @for k in &plan { @if let Some(s) = seances.iter().find(|s| s.0 == k.id) { @let m = s.2 * 10 / s.1; (barre(&format!("{} {}, {}", JOURS[k.jour as usize - 1], k.debut.format("%Hh%M"), k.titre()), &format!("{},{} sur {} séance{}", m / 10, m % 10, s.1, if s.1 > 1 { "s" } else { "" }), m, max)) } }
            @if seances.is_empty() { p.empty { "Aucun appel enregistré cette saison" } }
        }
        @if !absents.is_empty() {
            h2 { "Pas venus depuis 3 semaines (" (absents.len()) ")" }
            div.g { @for a in &absents { a.r href={"/adherents/" (a.id)} { div { strong { (a.prenom) " " (a.nom) } small { (a.lieu.as_deref().unwrap_or("")) } } } } }
        }
    }).into_response())
}

type Colonne = (&'static str, &'static str, fn(&Adherent, &Contexte) -> String);
/// Jamais de données de santé ici.
const COLONNES: [Colonne; 22] = [
    ("nom", "Nom", |a, _| a.nom.clone()),
    ("prenom", "Prénom", |a, _| a.prenom.clone()),
    ("naissance", "Naissance", |a, _| date(a.naissance)),
    ("age", "Âge", |a, _| age(auj(), a.naissance).to_string()),
    ("sexe", "Sexe", |a, _| a.sexe.clone()),
    ("categorie", "Catégorie", |a, c| c.categorie(a.naissance).map(|k| k.nom.clone()).unwrap_or_default()),
    ("cours", "Cours", |a, c| c.categorie(a.naissance).map(|k| k.cours.clone()).unwrap_or_default()),
    ("lieu", "Lieu", |a, _| a.lieu.clone().unwrap_or_default()),
    ("grade", "Grade", |a, _| a.grade.clone()),
    ("responsable", "Responsable", |a, _| a.responsable.clone()),
    ("tel1", "Téléphone 1", |a, _| a.tel1.clone()),
    ("tel2", "Téléphone 2", |a, _| a.tel2.clone()),
    ("email", "E-mail", |a, _| a.email.clone()),
    ("adresse", "Adresse", |a, _| format!("{} {} {}", a.adresse, a.code_postal, a.ville).trim().to_string()),
    ("licence", "Licence", |a, _| a.licence.clone().unwrap_or_default()),
    ("numero", "N° licence", |a, _| a.licence_numero.clone().unwrap_or_default()),
    ("certificat", "Certificat", |a, _| a.doc_type.clone().unwrap_or_default()),
    ("image", "Droit à l'image", |a, _| if a.droit_image == Some(true) { "oui" } else { "non" }.into()),
    ("du", "Dû (€)", |a, _| nombre(a.du)),
    ("paye", "Payé (€)", |a, _| nombre(a.paye)),
    ("reste", "Reste (€)", |a, _| nombre(a.reste())),
    ("complet", "Dossier complet", |a, _| if a.complet() { "oui" } else { "non" }.into()),
];
const MONTANTS: [&str; 3] = ["du", "paye", "reste"];
fn nombre(c: i64) -> String {
    format!("{}{},{:02}", if c < 0 { "-" } else { "" }, c.abs() / 100, c.abs() % 100)
}
const PDF_MAX: usize = 7;

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Export {
    q: String,
    cours: String,
    categorie: String,
    lieu: String,
    licence: String,
    dossier: String,
    paiement: String,
    colonne: Vec<String>,
    format: String,
}
impl Export {
    fn filtre(&self) -> Filtre {
        Filtre { q: self.q.clone(), cours: self.cours.clone(), categorie: self.categorie.clone(), lieu: self.lieu.clone(), licence: self.licence.clone(), dossier: self.dossier.clone(), paiement: self.paiement.clone(), ..Default::default() }
    }
}
async fn choisis(st: &Etat, c: &Contexte, e: &Export) -> sqlx::Result<Vec<Adherent>> {
    let f = e.filtre();
    let mut l = inscrits(&st.db, c).await?;
    l.retain(|a| f.garde(a, c));
    l.sort_by_key(|a| a.cle());
    Ok(l)
}
async fn vue(st: &Etat, u: &Utilisateur, c: &Contexte, e: &Export, erreur: Option<&str>) -> Resultat<Markup> {
    let l = choisis(st, c, e).await?;
    let f = e.filtre();
    let actifs: Vec<_> = f.paires().into_iter().filter(|p| !p.1.is_empty()).collect();
    let cadre = Cadre::charger(st, u, "exports", None).await?;
    Ok(cadre.page("Exports", html! {
        h1 { "Exports" }
        p.sub { (l.len()) " adhérent" @if l.len() > 1 { "s" } @if actifs.is_empty() { ", toute la saison " (c.saison) } @else { ", selon vos filtres : " (actifs.iter().map(|p| p.1.as_str()).collect::<Vec<_>>().join(", ")) } }
        @if !actifs.is_empty() { a.t href="/exports" { "Prendre tout le monde" } }
        @if let Some(e) = erreur { p.msg.ko role="alert" { (e) } }
        form method="post" action="/exports" {
            @for (k, v) in &actifs { input type="hidden" name=(k) value=(v); }
            h2 { "Colonnes" }
            div.cases { @for (k, t, _) in COLONNES { label { input type="checkbox" name="colonne" value=(k) checked[e.colonne.iter().any(|x| x == k)]; span { (t) } } } }
            div.deux.esp { button.p name="format" value="csv" { "Tableur (CSV)" } button.p name="format" value="pdf" { "PDF" } }
        }
        p.foot { "Le CSV s'ouvre dans Excel, LibreOffice ou Google Sheets. Le PDF prend " (PDF_MAX) " colonnes au plus. Les informations de santé ne sont jamais exportées, et chaque export est noté au journal." }
        p.foot { "Pour n'exporter qu'une partie, filtrez d'abord dans Adhérents, puis touchez « Exporter »." }
    }))
}
pub async fn exports(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Query(mut e): Query<Export>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    e.colonne = ["nom", "prenom", "cours", "lieu", "tel1", "email"].map(String::from).into();
    Ok(vue(&st, &u, &c, &e, None).await?.into_response())
}
/// Une cellule qui commence par = + - @ serait lue comme une formule par un tableur.
fn cellule(t: &str, montant: bool) -> String {
    let t = if !montant && t.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{t}") } else { t.to_string() };
    if t.contains([';', '"', '\n', '\r']) { format!("\"{}\"", t.replace('"', "\"\"")) } else { t }
}
pub async fn exporter(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Form(e): Form<Export>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let cols: Vec<&Colonne> = COLONNES.iter().filter(|k| e.colonne.iter().any(|x| x == k.0)).collect();
    let pdf = e.format == "pdf";
    let erreur = if cols.is_empty() { Some("Choisissez au moins une colonne.") } else if pdf && cols.len() > PDF_MAX { Some("Trop de colonnes pour le PDF : gardez-en 7 au plus, ou prenez le CSV.") } else { None };
    if let Some(x) = erreur {
        return Ok((axum::http::StatusCode::UNPROCESSABLE_ENTITY, vue(&st, &u, &c, &e, Some(x)).await?).into_response());
    }
    let l = choisis(&st, &c, &e).await?;
    let mut tx = st.db.begin().await?;
    let titres: Vec<&str> = cols.iter().map(|k| k.1).collect();
    journal::ecrire(&mut tx, Some(u.id), "export", "personne", None, json!({"texte": format!("{} adhérents en {} : {}", l.len(), if pdf { "PDF" } else { "CSV" }, titres.join(", "))})).await?;
    tx.commit().await?;
    let nom = format!("adherents-{}.{}", auj(), if pdf { "pdf" } else { "csv" });
    let corps = if pdf {
        let lignes: Vec<Vec<String>> = l.iter().map(|a| cols.iter().map(|k| k.2(a, &c)).collect()).collect();
        let mut d = Document::default();
        d.tableau(&format!("Adhérents {}, le {}", c.saison, date(auj())), &titres, &lignes);
        d.finir("Adhérents")
    } else {
        let mut t = format!("\u{feff}{}\r\n", titres.join(";"));
        for a in &l {
            t += &cols.iter().map(|k| cellule(&k.2(a, &c), MONTANTS.contains(&k.0))).collect::<Vec<_>>().join(";");
            t += "\r\n";
        }
        t.into_bytes()
    };
    Ok(([(header::CONTENT_TYPE, if pdf { "application/pdf" } else { "text/csv; charset=utf-8" }.to_string()), (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{nom}\""))], corps).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cellules_sans_formule() {
        assert_eq!(cellule("=1+1", false), "'=1+1");
        assert_eq!(cellule("-12,50", true), "-12,50");
        assert_eq!(cellule("a;\"b\"", false), "\"a;\"\"b\"\"\"");
        assert_eq!(nombre(-5), "-0,05");
    }
}

//! Chiffres de la saison en cours, et export de la liste des adhérents.
use axum::extract::{Extension, State};
use axum::http::header;
use axum::response::IntoResponse;
use axum_extra::extract::{Form, Query};
use maud::{Markup, html};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::types::Json;

use super::adherents::{Adherent, Contexte, Filtre, auj, inscrits, puces};
use crate::droits::Utilisateur;
use crate::erreurs::Resultat;
use crate::graphiques::{Donnees, Graphique, MESURES, Rendu, Saison, Seance, Versement, calculer, depart, dessiner, hauteur, imprimer};
use crate::metier::{age, euros};
use crate::pdf::{DROITE, Document, GAUCHE};
use crate::vues::{Cadre, a_corriger, aller, date, feuille, ic};
use crate::{Etat, journal};

#[derive(Clone, Deserialize, Serialize, Default)]
#[serde(default)]
pub struct Vue {
    saison: String,
    lieu: String,
    cours: String,
    #[serde(skip_serializing)]
    m: Option<String>,
}
impl Vue {
    fn lien(&self, chemin: &str, change: impl FnOnce(&mut Vue)) -> String {
        let mut v = self.clone();
        change(&mut v);
        let p: Vec<(&str, &str)> = [("saison", v.saison.as_str()), ("lieu", &v.lieu), ("cours", &v.cours)].into_iter().filter(|x| !x.1.is_empty()).collect();
        if p.is_empty() { chemin.into() } else { format!("{chemin}?{}", serde_html_form::to_string(&p).unwrap_or_default()) }
    }
    fn caches(&self) -> Markup {
        html! { @for (k, v) in [("saison", &self.saison), ("lieu", &self.lieu), ("cours", &self.cours)] { @if !v.is_empty() { input type="hidden" name=(k) value=(v); } } }
    }
}
async fn tableau(st: &Etat, u: &Utilisateur) -> sqlx::Result<Vec<Graphique>> {
    let v: Option<Json<Vec<Graphique>>> = sqlx::query_scalar("SELECT contenu FROM tableau_stat WHERE utilisateur_id = $1").bind(u.id).fetch_optional(&st.db).await?;
    Ok(v.map_or_else(depart, |v| v.0.into_iter().map(Graphique::valide).collect()))
}
/// Lit une seule fois ce qu'il faut pour tous les graphiques demandés.
async fn donnees(st: &Etat, v: &Vue, l: &[Graphique]) -> Resultat<(Donnees, Vec<(i64, String)>)> {
    let saisons: Vec<(i64, String)> = sqlx::query_as("SELECT id, libelle FROM saison WHERE annee <= (SELECT s.annee FROM saison s JOIN reglages r ON r.saison_id = s.id) ORDER BY annee").fetch_all(&st.db).await?;
    let choisie = v.saison.parse::<i64>().ok().and_then(|i| saisons.iter().position(|s| s.0 == i)).unwrap_or(saisons.len() - 1);
    let toutes = l.iter().any(|g| g.groupe == "saison");
    let mut lues = vec![];
    for (i, (id, _)) in saisons.iter().enumerate() {
        if i != choisie && !toutes {
            continue;
        }
        let c = Contexte::lire(&mut *st.db.acquire().await?, Some(*id)).await?;
        let mut adherents = inscrits(&st.db, &c).await?;
        adherents.retain(|a| (v.lieu.is_empty() || a.lieu.as_deref() == Some(&v.lieu)) && (v.cours.is_empty() || c.categorie(a.naissance).is_some_and(|k| k.cours == v.cours)));
        let versements: Vec<(i64, String, chrono::NaiveDate, i64)> = sqlx::query_as("SELECT x.adhesion_id, r.mode, r.le, x.centimes FROM affectation x JOIN reglement r ON r.id = x.reglement_id WHERE r.saison_id = $1 AND r.etat NOT IN ('annule','rejete')").bind(id).fetch_all(&st.db).await?;
        lues.push((i, Saison { c, adherents, versements: versements.into_iter().map(|(adhesion, mode, le, centimes)| Versement { adhesion, mode, le, centimes }).collect() }));
    }
    let place = lues.iter().position(|x| x.0 == choisie).unwrap_or(0);
    let mut seances: Vec<Seance> = sqlx::query_as("SELECT s.creneau_id, k.jour, k.debut, k.cours, l.nom AS lieu, s.le, (SELECT count(*) FROM presence p WHERE p.seance_id = s.id) + (SELECT count(*) FROM invite i WHERE i.seance_id = s.id) AS n
        FROM seance s JOIN creneau k ON k.id = s.creneau_id JOIN lieu l ON l.id = k.lieu_id WHERE s.le >= make_date($1, 7, 1) AND s.le < make_date($1 + 1, 7, 1)").bind(lues[place].1.c.annee).fetch_all(&st.db).await?;
    seances.retain(|s| s.n > 0 && (v.lieu.is_empty() || s.lieu == v.lieu) && (v.cours.is_empty() || s.cours == v.cours));
    Ok((Donnees { saisons: lues.into_iter().map(|x| x.1).collect(), choisie: place, seances }, saisons))
}
/// Les quatre nombres en tête de page.
fn reperes(d: &Donnees) -> [(String, &'static str, &'static str); 4] {
    let l = &d.saisons[d.choisie].adherents;
    let somme = |f: &dyn Fn(&Adherent) -> i64| l.iter().map(f).sum::<i64>();
    [
        (l.len().to_string(), if l.len() > 1 { "adhérents" } else { "adhérent" }, ""),
        (somme(&|a| a.complet() as i64).to_string(), "dossiers complets", "dossier=complet"),
        (euros(somme(&|a| a.paye)), "reçus", ""),
        (euros(somme(&|a| a.reste().max(0))), "restent à recevoir", "paiement=reste"),
    ]
}
pub async fn voir(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Query(v): Query<Vue>) -> Resultat {
    let l = tableau(&st, &u).await?;
    let (d, saisons) = donnees(&st, &v, &l).await?;
    let c = &d.saisons[d.choisie].c;
    let actuelle = c.saison_id == saisons[saisons.len() - 1].0;
    let mut absents: Vec<&Adherent> = vec![];
    if actuelle && !d.seances.is_empty() {
        let recents: Vec<i64> = sqlx::query_scalar("SELECT DISTINCT p.personne_id FROM presence p JOIN seance s ON s.id = p.seance_id WHERE s.le >= current_date - 21").fetch_all(&st.db).await?;
        absents = d.saisons[d.choisie].adherents.iter().filter(|a| !recents.contains(&a.id)).collect();
        absents.sort_by_key(|a| a.cle());
    }
    let ajout = v.lien("/statistiques/graphique", |_| {});
    let cadre = Cadre::charger(&st, &u, "statistiques", v.m.clone()).await?;
    Ok(cadre.page("Statistiques", html! {
        div.stats {
            div.ttl { h1 { "Statistiques" } button.rd2 hx-get=(ajout) hx-target="#dlg" aria-label="Ajouter un graphique" { (ic("ajouter")) } }
            @if saisons.len() > 1 { div.cs role="group" aria-label="Saison" { @for (id, n) in saisons.iter().rev() { a href=(v.lien("/statistiques", |x| x.saison = id.to_string())) aria-current=[(*id == c.saison_id).then_some("true")] { (n) } } } }
            @else { p.sub { "Saison " (c.saison) } }
            (puces("Cours", &v.cours, c.cours().into_iter().map(String::from), |k| v.lien("/statistiques", |x| x.cours = k.into())))
            (puces("Lieu", &v.lieu, c.lieux.iter().map(|k| k.1.clone()), |k| v.lien("/statistiques", |x| x.lieu = k.into())))
            div.k.k4 { @for (n, t, lien) in reperes(&d) {
                @if actuelle { a href=(format!("/adherents?{}&{lien}", serde_html_form::to_string([("cours", v.cours.as_str()), ("lieu", &v.lieu)]).unwrap_or_default())) { b { (n) } (t) } } @else { div { b { (n) } (t) } }
            } }
            div.graphes {
                @for (i, g) in l.iter().enumerate() {
                    section.graphe {
                        header { h2 { (g.titre()) } button.rd2 hx-get=(format!("{ajout}{}i={i}", if ajout.contains('?') { "&" } else { "?" })) hx-target="#dlg" aria-label={"Modifier : " (g.titre())} { (ic("crayon")) } }
                        (dessiner(&calculer(g, &d)))
                    }
                }
            }
            @if l.is_empty() { div.g { p.empty { "Aucun graphique. Ajoutez-en un avec le bouton +." } } }
            div.deux.esp { a.p.bt href=(v.lien("/statistiques/pdf", |_| {})) download="" { "Télécharger le PDF" } button.p.sec hx-get=(ajout) hx-target="#dlg" { "Ajouter un graphique" } }
            form method="post" action="/statistiques/ordre" { (v.caches()) button.t name="action" value="depart" { "Revenir aux graphiques de départ" } }
            p.foot { "Vos graphiques sont propres à votre compte. Le PDF reprend cette page, avec les mêmes filtres." }
            @if !absents.is_empty() {
                h2 { "Pas venus depuis 3 semaines (" (absents.len()) ")" }
                div.g { @for a in &absents { a.r href={"/adherents/" (a.id)} { div { strong { (a.prenom) " " (a.nom) } small { (a.lieu.as_deref().unwrap_or("")) } } } } }
            }
            div #bulle role="status" hidden {}
        }
    }).into_response())
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Choix {
    i: Option<usize>,
    mesure: String,
    groupe: String,
    detail: String,
    forme: String,
    saison: String,
    lieu: String,
    cours: String,
    action: String,
}
impl Choix {
    fn vue(&self) -> Vue {
        Vue { saison: self.saison.clone(), lieu: self.lieu.clone(), cours: self.cours.clone(), m: None }
    }
    fn graphique(&self) -> Graphique {
        Graphique { mesure: self.mesure.clone(), groupe: self.groupe.clone(), detail: self.detail.clone(), forme: self.forme.clone() }.valide()
    }
}
/// Feuille de réglage : chaque changement redessine l'aperçu et les choix encore possibles.
pub async fn composer(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Query(q): Query<Choix>) -> Resultat {
    let l = tableau(&st, &u).await?;
    let i = q.i.filter(|i| *i < l.len());
    let g = match i {
        Some(i) if q.mesure.is_empty() => l[i].clone(),
        _ => q.graphique(),
    };
    let (d, _) = donnees(&st, &q.vue(), std::slice::from_ref(&g)).await?;
    let liste = |nom: &str, titre: &str, v: &str, o: Vec<(&str, &str)>| html! { label.f { span { (titre) } select id={"c-" (nom)} name=(nom) hx-get="/statistiques/graphique" hx-include="#fm" hx-trigger="change" hx-target="#dlg" { @for (k, t) in o { option value=(k) selected[k == v] { (t) } } } } };
    let bouge = |a: &str, t: &str, classe: &str| html! { button class=(classe) type="button" hx-post="/statistiques/ordre" hx-vals=(json!({"action": a})) hx-include="#fm" hx-target="#dlg" { (t) } };
    Ok(feuille(if i.is_some() { "Modifier le graphique" } else { "Nouveau graphique" }, Some("/statistiques/graphique"), None, html! {
        @if let Some(i) = i { input type="hidden" name="i" value=(i); }
        (q.vue().caches())
        div.g {
            (liste("mesure", "Montrer", &g.mesure, MESURES.iter().map(|m| (m.0, m.1)).collect()))
            (liste("groupe", "Par", &g.groupe, g.groupes()))
            @if g.details().len() > 1 { (liste("detail", "Détail", &g.detail, g.details())) }
        }
        fieldset.seg { legend.cache { "Forme" } @for (k, t) in g.formes() { label { input type="radio" name="forme" id={"f-" (k)} value=(k) checked[k == g.forme] hx-get="/statistiques/graphique" hx-include="#fm" hx-trigger="change" hx-target="#dlg"; span { (t) } } } }
        section.graphe.apercu { header { h2 { (g.titre()) } } (dessiner(&calculer(&g, &d))) }
        button.p.esp { (if i.is_some() { "Enregistrer" } else { "Ajouter" }) }
        @if let Some(i) = i {
            div.deux { @if i > 0 { (bouge("monter", "Monter", "t")) } @if i + 1 < l.len() { (bouge("descendre", "Descendre", "t")) } (bouge("retirer", "Retirer", "t ko")) }
        }
    }).into_response())
}
const GRAPHIQUES_MAX: usize = 20;
async fn garder(st: &Etat, u: &Utilisateur, l: &[Graphique]) -> sqlx::Result<()> {
    sqlx::query("INSERT INTO tableau_stat (utilisateur_id, contenu) VALUES ($1,$2) ON CONFLICT (utilisateur_id) DO UPDATE SET contenu = excluded.contenu").bind(u.id).bind(Json(l)).execute(&st.db).await.map(|_| ())
}
pub async fn enregistrer(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Form(q): Form<Choix>) -> Resultat {
    let mut l = tableau(&st, &u).await?;
    match q.i {
        Some(i) if i < l.len() => l[i] = q.graphique(),
        _ if l.len() < GRAPHIQUES_MAX => l.push(q.graphique()),
        _ => return Ok(a_corriger(feuille("Nouveau graphique", None, Some("Vous avez déjà 20 graphiques. Retirez-en un d'abord."), html! {}))),
    }
    garder(&st, &u, &l).await?;
    Ok(aller(&q.vue().lien("/statistiques", |_| {})))
}
pub async fn ordonner(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, h: axum::http::HeaderMap, Form(q): Form<Choix>) -> Resultat {
    let vers = q.vue().lien("/statistiques", |_| {});
    let mut l = tableau(&st, &u).await?;
    match (q.action.as_str(), q.i.filter(|i| *i < l.len())) {
        ("depart", _) => {
            sqlx::query("DELETE FROM tableau_stat WHERE utilisateur_id = $1").bind(u.id).execute(&st.db).await?;
        }
        ("monter", Some(i)) if i > 0 => l.swap(i, i - 1),
        ("descendre", Some(i)) if i + 1 < l.len() => l.swap(i, i + 1),
        ("retirer", Some(i)) => {
            l.remove(i);
        }
        _ => {}
    }
    if q.action != "depart" {
        garder(&st, &u, &l).await?;
    }
    // Le lien « graphiques de départ » est un formulaire ordinaire, hors de la feuille.
    Ok(if h.contains_key("hx-request") { aller(&vers) } else { axum::response::Redirect::to(&vers).into_response() })
}

pub async fn pdf(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Query(v): Query<Vue>) -> Resultat {
    const ENCRE: [f32; 3] = [0.114, 0.114, 0.122];
    const GRIS: [f32; 3] = [0.431, 0.431, 0.451];
    let l = tableau(&st, &u).await?;
    let (d, _) = donnees(&st, &v, &l).await?;
    let association: String = sqlx::query_scalar("SELECT nom FROM reglages").fetch_one(&st.db).await?;
    let saison = d.saisons[d.choisie].c.saison.clone();
    let mut p = Document::default();
    p.pied = format!("{association}, statistiques {saison}");
    let haut = p.y;
    p.texte(GAUCHE, haut, &association, 10.0, false, GRIS);
    p.texte(GAUCHE, haut - 24.0, &format!("Statistiques {saison}"), 20.0, true, ENCRE);
    let filtres: Vec<&str> = [v.cours.as_str(), &v.lieu].into_iter().filter(|x| !x.is_empty()).collect();
    p.texte(GAUCHE, haut - 40.0, &format!("Au {}{}", date(auj()), if filtres.is_empty() { ", tous les cours et tous les lieux".to_string() } else { format!(", seulement : {}", filtres.join(", ")) }), 9.0, false, GRIS);
    let quart = (DROITE - GAUCHE) / 4.0;
    for (i, (n, t, _)) in reperes(&d).iter().enumerate() {
        p.texte(GAUCHE + quart * i as f32, haut - 74.0, n, 17.0, true, ENCRE);
        p.texte(GAUCHE + quart * i as f32, haut - 88.0, t, 8.5, false, GRIS);
    }
    p.ligne(GAUCHE, haut - 102.0, DROITE, haut - 102.0, 0.6, [0.878, 0.878, 0.898]);
    p.y = haut - 120.0;
    // Deux colonnes : chaque paire partage la même ligne, et un graphique n'est jamais coupé.
    let large = (DROITE - GAUCHE - 28.0) / 2.0;
    let rendus: Vec<Rendu> = l.iter().map(|g| calculer(g, &d)).collect();
    for paire in rendus.chunks(2) {
        let h = paire.iter().map(|r| hauteur(&p, r, large)).fold(0.0, f32::max);
        p.place(h);
        let y = p.y;
        for (i, r) in paire.iter().enumerate() {
            imprimer(&mut p, r, GAUCHE + i as f32 * (large + 28.0), y, large);
        }
        p.y = y - h;
    }
    let mut c = st.db.acquire().await?;
    journal::ecrire(&mut c, Some(u.id), "export", "statistiques", None, json!({"texte": format!("Statistiques {saison} en PDF, {} graphiques", l.len())})).await?;
    let nom = format!("statistiques-{saison}.pdf");
    Ok(([(header::CONTENT_TYPE, "application/pdf".to_string()), (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{nom}\""))], p.finir(&format!("Statistiques {saison}"))).into_response())
}

type Colonne = (&'static str, &'static str, fn(&Adherent, &Contexte) -> String);
/// Jamais de données de santé ici.
const COLONNES: [Colonne; 23] = [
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
    ("image", "Image, standard", |a, _| if a.droit_image == Some(true) { "oui" } else { "non" }.into()),
    ("reseaux", "Image, réseaux sociaux", |a, _| if a.image_reseaux == Some(true) { "oui" } else { "non" }.into()),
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

//! Liste et fiche des adhérents.
use axum::extract::{Extension, Path, Query, State};
use axum::response::IntoResponse;
use axum::Form;
use chrono::NaiveDate;
use maud::{Markup, html};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use sqlx::types::Json;
use std::collections::BTreeMap;

use crate::droits::{Action, Utilisateur};
use crate::erreurs::{Erreur, Resultat};
use crate::metier::{Situation, Tarif, age, age_saison, euros, lignes_licence, normaliser, trouve};
use crate::vues::{Cadre, aller, choix, date, feuille, ic, info, initiales, retour};
use crate::{Etat, journal};

#[derive(Clone, sqlx::FromRow)]
pub struct Categorie {
    pub id: i64,
    pub nom: String,
    pub age_min: i32,
    pub age_max: i32,
    pub cours: String,
    pub tarif_reduit: bool,
    pub licence_offerte: bool,
}

/// Réglages utiles aux écrans d'adhérents, lus une fois par demande.
pub struct Contexte {
    pub saison_id: i64,
    pub saison: String,
    pub annee: i32,
    pub tarif: Tarif,
    pub grades: Vec<String>,
    pub grades_reduits: Vec<String>,
    pub federations: Vec<String>,
    pub prix: BTreeMap<String, i64>,
    pub categories: Vec<Categorie>,
    pub lieux: Vec<(i64, String)>,
}
impl Contexte {
    pub async fn charger(db: &PgPool) -> sqlx::Result<Contexte> {
        Self::lire(&mut *db.acquire().await?, None).await
    }
    /// Réglages d'une saison, ou de celle en cours.
    pub async fn lire(db: &mut sqlx::PgConnection, saison: Option<i64>) -> sqlx::Result<Contexte> {
        #[derive(sqlx::FromRow)]
        struct Rangee {
            id: i64,
            libelle: String,
            annee: i32,
            #[sqlx(flatten)]
            tarif: Tarif,
            grades: Vec<String>,
            grades_reduits: Vec<String>,
            cat_reduites: Vec<i64>,
            cat_offertes: Vec<i64>,
            federations: Vec<String>,
            prix_licences: Json<BTreeMap<String, i64>>,
        }
        let r: Rangee = sqlx::query_as("SELECT s.*, r.grades, r.federations FROM reglages r JOIN saison s ON s.id = coalesce($1, r.saison_id)").bind(saison).fetch_one(&mut *db).await?;
        Ok(Contexte {
            saison_id: r.id,
            saison: r.libelle,
            annee: r.annee,
            tarif: r.tarif,
            grades: r.grades,
            grades_reduits: r.grades_reduits,
            federations: r.federations,
            prix: r.prix_licences.0,
            categories: sqlx::query_as("SELECT id, nom, age_min, age_max, cours, id = ANY($1) AS tarif_reduit, id = ANY($2) AS licence_offerte FROM categorie ORDER BY age_min").bind(&r.cat_reduites).bind(&r.cat_offertes).fetch_all(&mut *db).await?,
            lieux: sqlx::query_as("SELECT id, nom FROM lieu ORDER BY id").fetch_all(&mut *db).await?,
        })
    }
    pub fn categorie(&self, naissance: NaiveDate) -> Option<&Categorie> {
        let a = age_saison(self.annee, naissance);
        self.categories.iter().find(|c| (c.age_min..=c.age_max).contains(&a))
    }
    pub fn situation(&self, naissance: NaiveDate, grade: &str, fratrie: bool, pass: bool) -> Situation {
        let reduit = self
            .categorie(naissance)
            .filter(|c| c.tarif_reduit)
            .map(|c| c.nom.clone())
            .or_else(|| self.grades_reduits.iter().find(|g| *g == grade).map(|g| format!("ceinture {}", g.to_lowercase())));
        Situation { reduit, fratrie, pass }
    }
    /// Licences proposées par l'association.
    pub fn licences(&self) -> Vec<String> {
        if self.federations.is_empty() { vec!["Licence".into()] } else { self.federations.clone() }
    }
    pub fn lignes_licence(&self, naissance: NaiveDate, federation: &str, offerte: bool) -> Vec<(String, i64)> {
        let offerte = offerte || self.categorie(naissance).is_some_and(|c| c.licence_offerte);
        lignes_licence(federation, self.prix.get(federation).copied().unwrap_or(0), offerte)
    }
    pub fn cours(&self) -> Vec<&str> {
        let mut v: Vec<&str> = vec![];
        for c in &self.categories {
            if !v.contains(&c.cours.as_str()) {
                v.push(&c.cours);
            }
        }
        v
    }
}

#[derive(Clone, sqlx::FromRow)]
pub struct Adherent {
    pub id: i64,
    pub famille_id: i64,
    pub nom: String,
    pub prenom: String,
    pub naissance: NaiveDate,
    pub sexe: String,
    pub grade: String,
    pub tel: String,
    pub version: i32,
    pub responsable: String,
    pub tel1: String,
    pub tel2: String,
    pub email: String,
    pub email2: String,
    pub adresse: String,
    pub code_postal: String,
    pub ville: String,
    // Vide si la personne n'est pas inscrite pour la saison en cours.
    pub adhesion_id: Option<i64>,
    pub lieu_id: Option<i64>,
    pub lieu: Option<String>,
    pub fratrie: Option<bool>,
    pub reglement: Option<bool>,
    pub droit_image: Option<bool>,
    pub image_reseaux: Option<bool>,
    pub pass_code: Option<String>,
    pub doc_type: Option<String>,
    pub doc_le: Option<NaiveDate>,
    /// Un fichier déposé attend d'être vérifié.
    pub depose: bool,
    pub federation: Option<String>,
    pub licence_offerte: Option<bool>,
    pub licence: Option<String>,
    pub licence_numero: Option<String>,
    pub licence_le: Option<NaiveDate>,
    pub du: i64,
    pub paye: i64,
}
/// Ce que couvre chaque accord, dit partout de la même façon.
pub const IMAGE_STANDARD: &str = "Site internet, affichage au club, presse locale";
pub const IMAGE_RESEAUX: &str = "Facebook, Instagram et autres réseaux";
pub const ADHERENT: &str = "SELECT p.id, p.famille_id, p.nom, p.prenom, p.naissance, p.sexe, p.grade, p.tel, p.version,
  f.responsable, f.tel1, f.tel2, f.email, f.email2, f.adresse, f.code_postal, f.ville,
  a.id AS adhesion_id, a.lieu_id, l.nom AS lieu, a.fratrie, a.reglement, a.droit_image, a.image_reseaux, a.pass_code, a.doc_type, a.doc_le, a.doc_type IS NULL AND EXISTS (SELECT 1 FROM document d WHERE d.personne_id = p.id AND d.saison_id = a.saison_id AND d.etat = 'attente') AS depose, a.federation, a.licence_offerte, a.licence, a.licence_numero, a.licence_le,
  coalesce((SELECT sum(centimes) FROM adhesion_ligne x WHERE x.adhesion_id = a.id), 0)::bigint AS du,
  coalesce((SELECT sum(x.centimes) FROM affectation x JOIN reglement r ON r.id = x.reglement_id WHERE x.adhesion_id = a.id AND r.etat NOT IN ('annule','rejete')), 0)::bigint AS paye
  FROM personne p JOIN famille f ON f.id = p.famille_id
  LEFT JOIN adhesion a ON a.personne_id = p.id AND a.saison_id = $1
  LEFT JOIN lieu l ON l.id = a.lieu_id";

impl Adherent {
    pub fn complet(&self) -> bool {
        self.reglement == Some(true) && self.doc_type.is_some() && self.reste() <= 0
    }
    /// Négatif : trop-perçu.
    pub fn reste(&self) -> i64 {
        self.du - self.paye
    }
    pub fn pass(&self) -> bool {
        self.pass_code.as_deref().is_some_and(|p| !p.is_empty())
    }
    pub fn cle(&self) -> String {
        normaliser(&format!("{} {}", self.nom, self.prenom))
    }
    pub fn contact(&self) -> &str {
        [&self.tel1, &self.tel, &self.tel2].into_iter().find(|t| !t.is_empty()).map_or("", |t| t)
    }
}
pub async fn inscrits(db: &PgPool, c: &Contexte) -> sqlx::Result<Vec<Adherent>> {
    sqlx::query_as(&format!("{ADHERENT} WHERE a.id IS NOT NULL")).bind(c.saison_id).fetch_all(db).await
}
pub async fn un(db: &PgPool, c: &Contexte, id: i64) -> Resultat<Adherent> {
    sqlx::query_as(&format!("{ADHERENT} WHERE p.id = $2")).bind(c.saison_id).bind(id).fetch_optional(db).await?.ok_or(Erreur::Introuvable)
}
pub fn auj() -> NaiveDate {
    chrono::Local::now().date_naive()
}
fn tel(t: &str) -> Markup {
    let n: String = t.chars().filter(|c| c.is_ascii_digit() || *c == '+').collect();
    html! { @if !t.is_empty() { a href={"tel:" (n)} { (t) } } }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Filtre {
    pub q: String,
    pub cours: String,
    pub categorie: String,
    pub lieu: String,
    pub licence: String,
    pub dossier: String,
    pub paiement: String,
    pub tri: String,
    pub inverse: String,
    #[serde(skip_serializing)]
    pub m: Option<String>,
}
impl Filtre {
    fn lien(&self, change: impl FnOnce(&mut Filtre)) -> String {
        let mut f = self.clone();
        change(&mut f);
        let v: Vec<(&str, &String)> = f.paires().into_iter().filter(|p| !p.1.is_empty()).collect();
        format!("/adherents?{}", serde_html_form::to_string(&v).unwrap_or_default())
    }
    pub fn paires(&self) -> [(&'static str, &String); 9] {
        [("q", &self.q), ("cours", &self.cours), ("categorie", &self.categorie), ("lieu", &self.lieu), ("licence", &self.licence), ("dossier", &self.dossier), ("paiement", &self.paiement), ("tri", &self.tri), ("inverse", &self.inverse)]
    }
    fn actifs(&self) -> usize {
        [&self.categorie, &self.licence, &self.dossier, &self.paiement].iter().filter(|x| !x.is_empty()).count()
    }
    pub fn garde(&self, a: &Adherent, c: &Contexte) -> bool {
        let cat = c.categorie(a.naissance);
        let egal = |f: &str, v: Option<&str>| f.is_empty() || v == Some(f);
        trouve(&self.q, &format!("{} {} {} {} {}", a.prenom, a.nom, a.prenom, a.email, a.responsable))
            && egal(&self.cours, cat.map(|c| c.cours.as_str()))
            && egal(&self.categorie, cat.map(|c| c.nom.as_str()))
            && egal(&self.lieu, a.lieu.as_deref())
            && egal(&self.licence, Some(if a.licence.is_some() { "oui" } else { "non" }))
            && egal(&self.paiement, Some(if a.reste() <= 0 { "regle" } else { "reste" }))
            && egal(&self.dossier, Some(if a.complet() { "complet" } else { "incomplet" }))
    }
}

const TRIS: [(&str, &str, &str, &str); 4] = [
    ("nom", "Nom", "A à Z", "Z à A"),
    ("age", "Âge", "Plus jeunes", "Plus âgés"),
    ("cours", "Cours", "Petits d'abord", "Grands d'abord"),
    ("lieu", "Lieu", "A à Z", "Z à A"),
];

pub async fn liste(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Query(mut f): Query<Filtre>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let mut l = inscrits(&st.db, &c).await?;
    l.retain(|a| f.garde(a, &c));
    if !TRIS.iter().any(|t| t.0 == f.tri) {
        f.tri = "nom".into();
    }
    let rang = |a: &Adherent| c.categories.iter().position(|k| Some(&k.nom) == c.categorie(a.naissance).map(|x| &x.nom)).unwrap_or(99);
    l.sort_by_key(|a| a.cle());
    match f.tri.as_str() {
        "age" => l.sort_by_key(|a| std::cmp::Reverse(a.naissance)),
        "cours" => {
            let cours = c.cours();
            l.sort_by_key(|a| (cours.iter().position(|k| Some(*k) == c.categorie(a.naissance).map(|x| x.cours.as_str())), rang(a)));
        }
        "lieu" => l.sort_by_key(|a| normaliser(a.lieu.as_deref().unwrap_or(""))),
        _ => {}
    }
    let inv = f.inverse == "1";
    if inv {
        l.reverse();
    }
    let groupe = |a: &Adherent| match f.tri.as_str() {
        "cours" => Some(c.categorie(a.naissance).map_or("Sans cours".into(), |k| k.cours.clone())),
        "lieu" => a.lieu.clone(),
        _ => None,
    };
    let mut groupes: Vec<(Option<String>, Vec<&Adherent>)> = vec![];
    for a in &l {
        let g = groupe(a);
        match groupes.last_mut() {
            Some(x) if x.0 == g => x.1.push(a),
            _ => groupes.push((g, vec![a])),
        }
    }
    let modif = u.peut(Action::ModifierAdherents);
    let ici = f.lien(|_| {});
    let cadre = Cadre::charger(&st, &u, "adherents", f.m.clone()).await?;
    Ok(cadre.page("Adhérents", html! {
        div.ttl {
            h1 { "Adhérents" }
            details.mn { summary.rd2 aria-label="Trier" { (ic("tri")) }
                div.menu { small { "Trier par" } @for (k, t, a, b) in TRIS {
                    @let actif = f.tri == k;
                    a href=(f.lien(|x| { x.inverse = if actif && !inv { "1".into() } else { String::new() }; x.tri = k.into(); })) aria-current=[actif.then_some("true")] {
                        @if actif { (ic("ok")) } @else { svg aria-hidden="true" {} }
                        span { (t) } @if actif { em { (if inv { b } else { a }) } }
                    }
                } }
            }
            button.rd2 hx-get=(ici.replacen("/adherents", "/adherents/filtres", 1)) hx-target="#dlg" aria-label={"Filtrer, " (f.actifs()) " actifs"} { (ic("filtre")) @if f.actifs() > 0 { i { (f.actifs()) } } }
            @if modif { button.rd2 hx-get="/adherents/nouveau" hx-target="#dlg" aria-label="Ajouter un adhérent" { (ic("ajouter")) } }
        }
        form.esp action="/adherents" hx-get="/adherents" hx-trigger="input changed delay:250ms from:#q, submit" hx-select="#liste" hx-target="#liste" hx-swap="outerHTML" {
            @for (k, v) in f.paires() { @if k != "q" && !v.is_empty() { input type="hidden" name=(k) value=(v); } }
            label.s { (ic("chercher")) input #q name="q" type="search" value=(f.q) placeholder="Nom ou prénom" aria-label="Rechercher un adhérent" autocomplete="off"; }
        }
        (puces("Cours", &f.cours, c.cours().into_iter().map(String::from), |k| f.lien(|x| x.cours = k.into())))
        (puces("Lieu", &f.lieu, c.lieux.iter().map(|k| k.1.clone()), |k| f.lien(|x| x.lieu = k.into())))
        div #liste {
            div.cnt { span { (l.len()) " adhérent" @if l.len() > 1 { "s" } } @if f.actifs() > 0 { a.t href=(f.lien(|x| { x.categorie.clear(); x.licence.clear(); x.dossier.clear(); x.paiement.clear(); })) { "Effacer les filtres" } } @if modif && !l.is_empty() { a.t href=(ici.replacen("/adherents", "/exports", 1)) { "Exporter" } } }
            @if l.is_empty() { div.g { p.empty { "Aucun adhérent trouvé" } } }
            @for (t, g) in &groupes {
                @if let Some(t) = t { div.gh { (t) span { (g.len()) } } }
                div.g { @for a in g { (ligne(a, &c, modif)) } }
            }
        }
    }).into_response())
}

/// Rangée de choix rapides : « Tous », puis un bouton par valeur. Rien s'il n'y a qu'un choix.
pub fn puces(titre: &str, choisi: &str, valeurs: impl Iterator<Item = String>, lien: impl Fn(&str) -> String) -> Markup {
    let v: Vec<String> = valeurs.collect();
    html! { @if v.len() > 1 || !choisi.is_empty() { div.cs role="group" aria-label=(titre) {
        a href=(lien("")) aria-current=[choisi.is_empty().then_some("true")] { (if titre == "Lieu" { "Tous les lieux" } else { "Tous" }) }
        @for k in &v { a href=(lien(k)) aria-current=[(choisi == k).then_some("true")] { (k) } }
    } } }
}
fn ligne(a: &Adherent, c: &Contexte, modif: bool) -> Markup {
    let kv = |k: &str, v: &str| html! { @if !v.trim().is_empty() { dt { (k) } dd { (v) } } };
    html! {
        details.it name="adherent" {
            summary.r {
                (initiales(&a.prenom, &a.nom))
                div { strong { (a.prenom) " " (a.nom) } small { (age(auj(), a.naissance)) " ans" @if let Some(l) = &a.lieu { ", " (l) } } }
                span.e { @if a.complet() { span.ok { "Complet" } } @else if a.reste() > 0 { span.att { (euros(a.reste())) } } @else { span.att { "À compléter" } } }
                (ic("suite"))
            }
            dl.kv {
                (kv("Responsable", &a.responsable))
                (kv("Téléphone", a.contact()))
                (kv("E-mail", &a.email))
                (kv("Adresse", &format!("{} {} {}", a.adresse, a.code_postal, a.ville)))
                (kv("Catégorie", c.categorie(a.naissance).map_or("", |k| &k.nom)))
                (kv("Grade", &a.grade))
                dt { "Paiement" } dd { a.t href={"/adherents/" (a.id) "?onglet=paiements"} { (solde(a)) } }
                dt { "Licence" } dd { (etat_validation(a, "licences", modif)) }
                dt { "Certificat" } dd { (etat_validation(a, "documents", modif)) }
            }
            div.qa {
                @if modif && a.reste() > 0 { button hx-get={"/adherents/" (a.id) "/paiement"} hx-target="#dlg" { (ic("cheques")) "Encaisser" } }
                @if !a.contact().is_empty() { a href={"tel:" (a.contact().replace(' ', ""))} { (ic("tel")) "Appeler" } }
                a href={"/adherents/" (a.id)} { (ic("fiche")) "Fiche" }
                @if modif { button hx-get={"/adherents/" (a.id) "/modifier"} hx-target="#dlg" { (ic("crayon")) "Modifier" } }
            }
        }
    }
}

pub fn solde(a: &Adherent) -> Markup {
    html! {
        @match a.reste() {
            0 => span.ok { "Réglé" },
            r if r < 0 => span.att { "Trop-perçu " (euros(-r)) },
            r => span.att { "Reste " (euros(r)) },
        }
    }
}

/// État d'une licence ou d'un document, avec le bouton pour l'enregistrer ou le corriger.
pub fn etat_validation(a: &Adherent, genre: &str, modif: bool) -> Markup {
    let (fait, absent, bouton) = if genre == "licences" {
        (a.licence.as_ref().map(|l| format!("{l} validée")), "À valider", "Valider")
    } else {
        (a.doc_type.as_ref().map(|d| if d == "Attestation" { "Attestation reçue".to_string() } else { "Certificat reçu".into() }), "Manquant", "Marquer reçu")
    };
    let url = format!("/adherents/{}/validation/{genre}", a.id);
    html! {
        @match (fait, modif) {
            (Some(t), true) => button.t.ok hx-get=(url) hx-target="#dlg" { (t) },
            (Some(t), false) => span.ok { (t) },
            (None, true) => button.t hx-get=(url) hx-target="#dlg" { (bouton) },
            (None, false) => span.att { (absent) },
        }
    }
}

pub async fn filtres(State(st): State<Etat>, Query(f): Query<Filtre>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let o = |v: Vec<(&str, &str)>| -> Vec<(String, String)> { std::iter::once(("", "Tous")).chain(v).map(|(a, b)| (a.into(), b.into())).collect() };
    let cats: Vec<(&str, &str)> = c.categories.iter().map(|k| (k.nom.as_str(), k.nom.as_str())).collect();
    Ok(html! {
        form #fm action="/adherents" {
            div.hd { button.t type="button" data-fermer="" { "Annuler" } strong #dt { "Filtrer" } span {} }
            @for (k, v) in f.paires() { @if ["q", "cours", "lieu", "tri", "inverse"].contains(&k) && !v.is_empty() { input type="hidden" name=(k) value=(v); } }
            div.g {
                (choix("categorie", "Catégorie", &f.categorie, &o(cats)))
                (choix("paiement", "Paiement", &f.paiement, &o(vec![("regle", "Réglé"), ("reste", "Reste à régler")])))
                (choix("licence", "Licence", &f.licence, &o(vec![("oui", "Validée"), ("non", "À valider")])))
                (choix("dossier", "Dossier", &f.dossier, &o(vec![("complet", "Complet"), ("incomplet", "À compléter")])))
            }
            button.p.esp { "Afficher" }
        }
    }.into_response())
}

#[derive(Deserialize, Default)]
pub struct Onglet {
    onglet: Option<String>,
    m: Option<String>,
}
pub async fn fiche(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>, Query(o): Query<Onglet>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let a = un(&st.db, &c, id).await?;
    let modif = u.peut(Action::ModifierAdherents);
    let onglet = o.onglet.as_deref().unwrap_or("infos");
    let cat = c.categorie(a.naissance);
    let famille: Vec<Adherent> = sqlx::query_as(&format!("{ADHERENT} WHERE p.famille_id = $2 AND p.id <> $3 ORDER BY p.naissance")).bind(c.saison_id).bind(a.famille_id).bind(id).fetch_all(&st.db).await?;
    let saisons: Vec<(String, String, Option<String>)> =
        sqlx::query_as("SELECT s.libelle, l.nom, a.licence FROM adhesion a JOIN saison s ON s.id = a.saison_id JOIN lieu l ON l.id = a.lieu_id WHERE a.personne_id = $1 ORDER BY s.annee DESC").bind(id).fetch_all(&st.db).await?;
    let url = format!("/adherents/{id}");
    let nom = format!("{} {}", a.prenom, a.nom);
    let ans = age(auj(), a.naissance);
    let paiements = if onglet == "paiements" { super::paiements::onglet(&st, &c, &a, modif).await? } else { html! {} };
    let documents = if onglet == "dossier" { super::documents::de_la_personne(&st, id).await? } else { vec![] };
    let (venues, derniere): (i64, Option<NaiveDate>) =
        sqlx::query_as("SELECT count(*), max(s.le) FROM presence p JOIN seance s ON s.id = p.seance_id WHERE p.personne_id = $1 AND s.le >= make_date($2, 7, 1)").bind(id).bind(c.annee).fetch_one(&st.db).await?;
    let cadre = Cadre::charger(&st, &u, "adherents", o.m).await?;
    Ok(cadre.page(&nom, html! {
        (retour("/adherents", "Adhérents"))
        div.top { span.ph { (initiales(&a.prenom, &a.nom)) } div {
            h1 { (nom) }
            p.sub { (ans) " ans" @if let Some(k) = cat { ", " (k.cours) } @if let Some(l) = &a.lieu { ", " (l) } }
            @if a.adhesion_id.is_none() { p.att { "Pas inscrit pour " (c.saison) } }
            @else if a.complet() { p.ok { "Dossier complet" } } @else { p.att { "Dossier à compléter" } }
        } }
        @if a.adhesion_id.is_none() && modif { button.p.esp hx-get={(url) "/reinscrire"} hx-target="#dlg" { "Réinscrire pour " (c.saison) } }
        div.seg.esp role="group" aria-label="Partie de la fiche" {
            @for (k, t) in [("infos", "Infos"), ("paiements", "Paiements"), ("dossier", "Dossier")] { a href={(url) "?onglet=" (k)} aria-current=[(onglet == k).then_some("true")] { (t) } }
        }
        @match onglet {
            "paiements" => { (paiements) }
            "dossier" => {
                @if a.adhesion_id.is_some() {
                    h2 { "Dossier " (c.saison) }
                    div.g {
                        div.r { div { "Règlement intérieur" } @if a.reglement == Some(true) { span.ok { "Accepté" } } @else { span.att { "Non accepté" } } }
                        div.r { div { "Certificat médical" @if let Some(d) = a.doc_le { br; small { "Reçu le " (date(d)) } } } @if a.depose { @if u.peut(Action::VoirSante) { button.t hx-get={(url) "/documents"} hx-target="#dlg" { "À vérifier" } } @else { span.att { "Déposé, à vérifier" } } } @else { (etat_validation(&a, "documents", modif)) } }
                        div.r { div { "Licence" @if let Some(d) = a.licence_le { br; small { "Validée le " (date(d)) @if let Some(n) = a.licence_numero.as_deref().filter(|n| !n.is_empty()) { ", n° " (n) } } } } (etat_validation(&a, "licences", modif)) }
                        @for (t, d, v) in [("Droit à l'image, standard", IMAGE_STANDARD, a.droit_image), ("Droit à l'image, réseaux sociaux", IMAGE_RESEAUX, a.image_reseaux)] { div.r { div { (t) br; small { (d) } } @if v == Some(true) { span { "Autorisé" } } @else { span.att { "Non autorisé" } } } }
                        @if let Some(p) = a.pass_code.as_deref().filter(|p| !p.is_empty()) { div.r { div { "Pass'Sport" } span { (p) } } }
                    }
                }
                (super::documents::dans_la_fiche(&a, &documents, &u))
                @if u.peut(Action::VoirSante) {
                    h2 { "Santé" }
                    div.g { button.r hx-get={(url) "/sante"} hx-target="#dlg" { div { "Voir les informations de santé" br; small { "Chaque consultation est notée au journal" } } (ic("suite")) } }
                }
                h2 { "Saisons" }
                div.g { @for (s, l, lic) in &saisons { div.r { div { (s) br; small { (l) } } span.sub { (lic.as_deref().unwrap_or("Sans licence")) } } } }
            }
            _ => {
                @if !a.responsable.is_empty() || ans < 18 {
                    h2 { "Responsable" }
                    div.g { (info("Nom", html! { (a.responsable) })) (info("Téléphone 1", tel(&a.tel1))) @if !a.tel2.is_empty() { (info("Téléphone 2", tel(&a.tel2))) } }
                }
                h2 { "Coordonnées" }
                div.g {
                    @if !a.tel.is_empty() || ans >= 18 { (info("Téléphone", tel(&a.tel))) }
                    (info("E-mail", html! { (a.email) }))
                    @if !a.email2.is_empty() { (info("Autre e-mail", html! { (a.email2) })) }
                    (info("Adresse", html! { @if !a.adresse.is_empty() || !a.ville.is_empty() { (a.adresse) br; (a.code_postal) " " (a.ville) } }))
                }
                h2 { "Pratique" }
                div.g {
                    (info("Naissance", html! { (date(a.naissance)) }))
                    (info("Sexe", html! { (match a.sexe.as_str() { "F" => "Féminin", "M" => "Masculin", _ => "" }) }))
                    (info("Catégorie", html! { (cat.map_or("", |k| &k.nom)) }))
                    (info("Cours suivis", html! { (venues) @if let Some(d) = derniere { ", dernier le " (date(d)) } }))
                    @if !c.grades.is_empty() { (info("Grade", html! { (a.grade) })) }
                }
                @if modif { button.t.esp hx-get={(url) "/modifier"} hx-target="#dlg" { (ic("crayon")) "Modifier les informations" } }
                h2 { "Famille" }
                div.g {
                    @for f in &famille { a.r href={"/adherents/" (f.id)} { (initiales(&f.prenom, &f.nom)) div { strong { (f.prenom) " " (f.nom) } small { (age(auj(), f.naissance)) " ans" @if f.adhesion_id.is_none() { ", pas inscrit cette saison" } } } (ic("suite")) } }
                    @if modif { button.r.t hx-get={"/adherents/nouveau?famille=" (a.famille_id)} hx-target="#dlg" { "Ajouter un membre de la famille" } }
                    @else if famille.is_empty() { p.empty { "Aucun autre membre" } }
                }
            }
        }
    }).into_response())
}

pub async fn sante(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>) -> Resultat {
    let mut tx = st.db.begin().await?;
    let nom: Option<String> = sqlx::query_scalar("SELECT prenom || ' ' || nom FROM personne WHERE id = $1").bind(id).fetch_optional(&mut *tx).await?;
    let nom = nom.ok_or(Erreur::Introuvable)?;
    let t: Option<String> = sqlx::query_scalar("SELECT texte FROM sante WHERE personne_id = $1").bind(id).fetch_optional(&mut *tx).await?;
    journal::ecrire(&mut tx, Some(u.id), "consultation", "sante", Some(id), serde_json::json!({})).await?;
    tx.commit().await?;
    Ok(feuille("Santé", Some(&format!("/adherents/{id}/sante")), None, html! {
        p.msg { (nom) }
        textarea name="texte" maxlength="2000" aria-label="Informations de santé" placeholder="Allergies, traitement d'urgence… Laissez vide s'il n'y a rien à signaler." { (t.unwrap_or_default()) }
        p.foot { "Notez seulement ce qui est utile pendant les cours." }
        button.p.esp { "Enregistrer" }
    }).into_response())
}
#[derive(Deserialize)]
pub struct Texte {
    texte: String,
}
pub async fn enregistrer_sante(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>, Form(t): Form<Texte>) -> Resultat {
    let t: String = t.texte.trim().chars().filter(|c| !c.is_control() || *c == '\n').take(2000).collect();
    let mut tx = st.db.begin().await?;
    let existe: Option<i64> = sqlx::query_scalar("SELECT id FROM personne WHERE id = $1 FOR UPDATE").bind(id).fetch_optional(&mut *tx).await?;
    existe.ok_or(Erreur::Introuvable)?;
    ecrire_sante(&mut tx, u.id, id, &t).await?;
    tx.commit().await?;
    Ok(aller(&format!("/adherents/{id}?onglet=dossier&m=sante")))
}
/// Le contenu n'est jamais recopié dans le journal.
pub async fn ecrire_sante(c: &mut sqlx::PgConnection, auteur: i64, id: i64, t: &str) -> sqlx::Result<()> {
    if t.is_empty() {
        sqlx::query("DELETE FROM sante WHERE personne_id = $1").bind(id).execute(&mut *c).await?;
    } else {
        sqlx::query("INSERT INTO sante (personne_id, texte) VALUES ($1,$2) ON CONFLICT (personne_id) DO UPDATE SET texte = excluded.texte").bind(id).bind(t).execute(&mut *c).await?;
    }
    journal::ecrire(c, Some(auteur), "modification", "sante", Some(id), serde_json::json!({"renseigne": !t.is_empty()})).await
}

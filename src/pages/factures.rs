//! Factures et avoirs. Le contenu est figé à la création ; seul l'état du paiement évolue.
use axum::extract::{Extension, Path, State};
use axum::http::header;
use axum::response::IntoResponse;
use axum_extra::extract::{Form, Query};
use chrono::{Datelike, NaiveDate};
use maud::{Markup, html};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::types::Json;

use super::adherents::{ADHERENT, Adherent, Contexte, auj, inscrits, un};
use super::paiements::{PAIEMENT, Paiement};
use crate::droits::{Action, Utilisateur};
use crate::erreurs::{Erreur, Resultat};
use crate::metier::{euros, euros_facture, trouve};
use crate::pdf::{Document, Image, mesurer};
use crate::vues::{Cadre, a_corriger, aller, champ, date, feuille, ic, initiales, retour};
use crate::{Etat, journal};

#[derive(Clone, Serialize, Deserialize)]
struct Personne {
    nom: String,
    /// Vides sur les factures d'avant la version 0.7 : le nom complet suffit alors.
    #[serde(default)]
    famille: String,
    #[serde(default)]
    prenom: String,
    lignes: Vec<(String, i64)>,
}
/// Aspect des factures : couleurs, images et nom de la cotisation.
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Presentation {
    pub nom: String,
    pub titre: String,
    pub accent: String,
    pub cotisation: String,
    pub logo: Option<i64>,
    pub tampon: Option<i64>,
}
impl Default for Presentation {
    fn default() -> Self {
        Presentation { nom: "#1d1d1f".into(), titre: "#1d1d1f".into(), accent: "#0066cc".into(), cotisation: "Cotisation".into(), logo: None, tampon: None }
    }
}
/// Tout ce qui est imprimé, copié le jour de la création.
#[derive(Clone, Serialize, Deserialize)]
struct Contenu {
    association: String,
    adresse: String,
    identifiant: String,
    contact: String,
    #[serde(default)]
    telephone: String,
    mentions: String,
    #[serde(default)]
    presentation: Presentation,
    client: String,
    #[serde(default)]
    client_email: String,
    client_adresse: String,
    saison: String,
    personnes: Vec<Personne>,
    #[serde(default)]
    motif: String,
    #[serde(default)]
    origine: String,
}
#[derive(sqlx::FromRow)]
pub struct Facture {
    id: i64,
    annee: i32,
    rang: i32,
    le: NaiveDate,
    total: i64,
    contenu: Json<Contenu>,
    avoir_de: Option<i64>,
    avoir_id: Option<i64>,
    auteur: String,
    paye: i64,
    courriel: Option<String>,
}
const FACTURE: &str = "SELECT f.id, f.annee, f.rang, f.le, f.total, f.contenu, f.avoir_de, (SELECT id FROM facture v WHERE v.avoir_de = f.id) AS avoir_id, u.nom AS auteur,
  (SELECT etat FROM courriel c WHERE c.facture_id = f.id ORDER BY (c.etat = 'echec'), c.id DESC LIMIT 1) AS courriel,
  coalesce((SELECT sum(x.centimes) FROM facture_adhesion fa JOIN affectation x ON x.adhesion_id = fa.adhesion_id JOIN reglement r ON r.id = x.reglement_id WHERE fa.facture_id = f.id AND r.etat NOT IN ('annule','rejete')), 0)::bigint AS paye
  FROM facture f JOIN utilisateur u ON u.id = f.auteur_id";

#[derive(PartialEq, Clone, Copy)]
enum Statut {
    Avoir,
    Annulee,
    Acquittee,
    ARegler,
}
impl Facture {
    fn numero(&self) -> String {
        format!("{}-{:04}", self.annee, self.rang)
    }
    /// « Facture_2026-0015_DUPONT_Lea.pdf », sans accent ni signe gênant pour un nom de fichier.
    fn fichier(&self) -> String {
        let p = self.contenu.personnes.first();
        let nom = p.map_or(String::new(), |p| if p.famille.is_empty() { p.nom.clone() } else { format!("{} {}", p.famille.to_uppercase(), p.prenom) });
        let net: String = nom.chars().filter_map(|c| match c {
            ' ' | '-' => Some('_'),
            'À'..='Å' => Some('A'), 'È'..='Ë' => Some('E'), 'Ì'..='Ï' => Some('I'), 'Ò'..='Ö' => Some('O'), 'Ù'..='Ü' => Some('U'), 'Ç' => Some('C'),
            'à'..='å' => Some('a'), 'è'..='ë' => Some('e'), 'ì'..='ï' => Some('i'), 'ò'..='ö' => Some('o'), 'ù'..='ü' => Some('u'), 'ç' => Some('c'),
            c if c.is_ascii_alphanumeric() => Some(c),
            _ => None,
        }).collect();
        format!("{}_{}{}{net}.pdf", self.genre(), self.numero(), if net.is_empty() { "" } else { "_" })
    }
    fn genre(&self) -> &'static str {
        if self.avoir_de.is_some() { "Avoir" } else { "Facture" }
    }
    fn titre(&self) -> String {
        format!("{} {}", self.genre(), self.numero())
    }
    /// Un chèque reçu compte tout de suite. S'il est annulé ou rejeté, la facture redevient « à régler ».
    fn statut(&self) -> Statut {
        match (self.avoir_de, self.avoir_id) {
            (Some(_), _) => Statut::Avoir,
            (_, Some(_)) => Statut::Annulee,
            _ if self.paye >= self.total => Statut::Acquittee,
            _ => Statut::ARegler,
        }
    }
    fn etat(&self) -> Markup {
        html! { @match self.statut() {
            Statut::Avoir => span.sub { "Avoir" },
            Statut::Annulee => span.ko { "Annulée" },
            Statut::Acquittee => span.ok { "Acquittée" },
            Statut::ARegler => span.att { "À régler" },
        } }
    }
    fn noms(&self) -> String {
        self.contenu.personnes.iter().map(|p| p.nom.as_str()).collect::<Vec<_>>().join(", ")
    }
    fn ligne(&self) -> Markup {
        html! { a.r href={"/factures/" (self.id)} { div { strong { (self.numero()) } small { (self.noms()) br; "Le " (date(self.le)) } } span.e { span.num.an[self.statut() == Statut::Annulee] { (euros(self.total)) } br; small { (self.etat()) } } (ic("suite")) } }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Demande {
    q: String,
    etat: String,
    m: Option<String>,
}
pub async fn liste(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Query(d): Query<Demande>) -> Resultat {
    let mut l: Vec<Facture> = sqlx::query_as(&format!("{FACTURE} ORDER BY f.annee DESC, f.rang DESC")).fetch_all(&st.db).await?;
    l.retain(|f| {
        trouve(&d.q, &format!("{} {} {}", f.numero().replace('-', " "), f.noms(), f.contenu.client))
            && match d.etat.as_str() {
                "a-regler" => f.statut() == Statut::ARegler,
                "non-envoyees" => f.courriel.as_deref().is_none_or(|e| e == "echec") && f.statut() != Statut::Annulee,
                "acquittees" => f.statut() == Statut::Acquittee,
                _ => true,
            }
    });
    let lien = |e: &str| format!("/factures?{}", serde_html_form::to_string([("q", d.q.as_str()), ("etat", e)]).unwrap_or_default());
    let cadre = Cadre::charger(&st, &u, "factures", d.m.clone()).await?;
    Ok(cadre.page("Factures", html! {
        (super::paiements::entete(&u, "factures", html! { button.rd2 hx-get="/factures/nouvelle" hx-target="#dlg" aria-label="Nouvelle facture" { (ic("ajouter")) } }))
        form.esp action="/factures" hx-get="/factures" hx-trigger="input changed delay:250ms from:#q, submit" hx-select="#liste" hx-target="#liste" hx-swap="outerHTML" {
            @if !d.etat.is_empty() { input type="hidden" name="etat" value=(d.etat); }
            label.s { (ic("chercher")) input #q name="q" type="search" value=(d.q) placeholder="Nom, prénom ou numéro" aria-label="Rechercher une facture" autocomplete="off"; }
        }
        div.cs role="group" aria-label="État" { @for (k, t) in [("", "Toutes"), ("a-regler", "À régler"), ("acquittees", "Acquittées"), ("non-envoyees", "Non envoyées")] { a href=(lien(k)) aria-current=[(d.etat == k).then_some("true")] { (t) } } }
        div #liste {
            div.cnt { span { (l.len()) " document" @if l.len() > 1 { "s" } } }
            div.g { @for f in &l { (f.ligne()) } @if l.is_empty() { p.empty { "Aucune facture" } } }
        }
    }).into_response())
}
/// Pour la fiche : factures d'une adhésion, de la plus récente à la plus ancienne.
pub async fn bloc(st: &Etat, a: &Adherent, modif: bool) -> sqlx::Result<Markup> {
    let l: Vec<Facture> = sqlx::query_as(&format!("{FACTURE} WHERE f.id IN (SELECT facture_id FROM facture_adhesion WHERE adhesion_id = $1) ORDER BY f.id DESC")).bind(a.adhesion_id).fetch_all(&st.db).await?;
    let active = l.iter().any(|f| matches!(f.statut(), Statut::Acquittee | Statut::ARegler));
    Ok(html! {
        h2 { "Factures" }
        div.g {
            @for f in &l { @if modif { (f.ligne()) } @else { div.r { div { (f.titre()) } (f.etat()) } } }
            @if modif && !active { button.r.t hx-get={"/factures/nouvelle?personne=" (a.id)} hx-target="#dlg" { "Créer la facture" } }
            @else if l.is_empty() { p.empty { "Aucune facture" } }
        }
    })
}

/// Membres inscrits de la famille qui n'ont pas de facture en cours de validité.
async fn a_facturer(c: &mut sqlx::PgConnection, cx: &Contexte, famille: i64) -> sqlx::Result<Vec<Adherent>> {
    sqlx::query_as(&format!("{ADHERENT} WHERE p.famille_id = $2 AND a.id IS NOT NULL AND NOT EXISTS (
        SELECT 1 FROM facture_adhesion fa JOIN facture f ON f.id = fa.facture_id WHERE fa.adhesion_id = a.id AND f.avoir_de IS NULL AND NOT EXISTS (SELECT 1 FROM facture v WHERE v.avoir_de = f.id)) ORDER BY p.naissance"))
        .bind(cx.saison_id).bind(famille).fetch_all(c).await
}
async fn preparer(c: &mut sqlx::PgConnection, cx: &Contexte, l: &[&Adherent]) -> Resultat<Contenu> {
    let (association, adresse, identifiant, contact, telephone, mentions, presentation): (String, String, String, String, String, String, Json<Presentation>) =
        sqlx::query_as("SELECT nom, adresse, identifiant, contact, telephone, mentions, presentation FROM reglages").fetch_one(&mut *c).await?;
    let presentation = presentation.0;
    let a = l.first().ok_or(Erreur::Introuvable)?;
    let mut personnes = vec![];
    for a in l {
        let mut lignes: Vec<(String, i64)> = sqlx::query_as("SELECT libelle, centimes FROM adhesion_ligne WHERE adhesion_id = $1 ORDER BY genre = 'ajustement', genre, id").bind(a.adhesion_id).fetch_all(&mut *c).await?;
        // « Cotisation Judo — Benjamins — 2026-2027 »
        for x in lignes.iter_mut().filter(|x| x.0 == "Cotisation") {
            x.0 = [presentation.cotisation.as_str(), cx.categorie(a.naissance).map_or("", |k| &k.nom), &cx.saison].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" — ");
        }
        personnes.push(Personne { nom: format!("{} {}", a.prenom, a.nom), famille: a.nom.clone(), prenom: a.prenom.clone(), lignes });
    }
    Ok(Contenu {
        association, adresse, identifiant, contact, telephone, mentions, presentation,
        client_email: a.email.clone(),
        client: format!("{} {}", a.nom.to_uppercase(), a.prenom),
        client_adresse: [a.adresse.clone(), format!("{} {}", a.code_postal, a.ville)].iter().map(|x| x.trim()).filter(|x| !x.is_empty()).collect::<Vec<_>>().join("\n"),
        saison: cx.saison.clone(),
        personnes,
        motif: String::new(),
        origine: String::new(),
    })
}
/// Coordonnées avec leur étiquette, comme sur le modèle.
fn coordonnees(c: &Contenu) -> Vec<(&'static str, String)> {
    let mut v = vec![];
    for (i, l) in c.adresse.lines().filter(|l| !l.trim().is_empty()).enumerate() {
        v.push((if i == 0 { "ADRESSE :" } else { "" }, l.to_string()));
    }
    if !c.identifiant.is_empty() {
        let chiffres = c.identifiant.chars().filter(|x| !x.is_whitespace()).all(|x| x.is_ascii_digit());
        v.push((if chiffres { "Siret :" } else { "Identifiant :" }, c.identifiant.clone()));
    }
    if !c.telephone.is_empty() {
        v.push(("Téléphone :", c.telephone.clone()));
    }
    if c.telephone.is_empty() && !c.contact.is_empty() {
        v.push((if c.contact.contains('@') { "E-mail :" } else { "Contact :" }, c.contact.clone()));
    }
    v
}
fn client(c: &Contenu) -> Vec<String> {
    [c.client.as_str(), &c.client_email].into_iter().chain(c.client_adresse.lines()).filter(|x| !x.is_empty()).map(String::from).collect()
}
/// Une ligne par personne, remises comprises, puis une ligne de licence si elle est facturée à part.
/// Description, nom, prénom, montant.
fn rangs(c: &Contenu) -> Vec<(String, String, String, i64)> {
    let mut v = vec![];
    for p in &c.personnes {
        let (nom, prenom) = if p.famille.is_empty() { (p.nom.clone(), String::new()) } else { (p.famille.to_uppercase(), p.prenom.clone()) };
        let (licence, cotisation): (Vec<_>, Vec<_>) = p.lignes.iter().partition(|l| l.0.starts_with("Licence"));
        for (l, suite) in [(cotisation, ""), (licence.clone(), if licence.len() > 1 { " offerte" } else { "" })] {
            if let Some(t) = l.first() {
                v.push((format!("{}{suite}", t.0), nom.clone(), prenom.clone(), l.iter().map(|x| x.1).sum()));
            }
        }
    }
    v
}
/// La facture à l'écran. Le PDF suit la même présentation.
fn papier(c: &Contenu, titre: &str, le: NaiveDate, total: i64, remarques: Markup, sommes: &[(&str, i64)]) -> Markup {
    let p = &c.presentation;
    html! {
        div.pap.fac data-c1=(p.nom) data-c2=(p.titre) data-c3=(p.accent) {
            div.bande {}
            div.tete {
                div { p.asso { (c.association) } dl { @for (k, v) in coordonnees(c) { dt { (k) } dd { (v) } } } }
                @if let Some(i) = p.logo { img src={"/image/" (i)} alt="Logo"; }
            }
            h3 { (titre) } p.le { (if c.origine.is_empty() { "Créée le " } else { "Créé le " }) (date(le)) }
            @if !c.origine.is_empty() { p { small { "Annule la facture " (c.origine) ". Motif : " (c.motif) } } }
            p.pour { b { (if c.origine.is_empty() { "Facture pour" } else { "Avoir pour" }) } @for l in client(c) { br; (l) } }
            table {
                thead { tr { th { "Description" } th.gd { "Nom" } th.gd { "Prénom" } th.gd { "Qté" } th.gd { "Prix unitaire" } th { "Prix total" } } }
                tbody { @for (t, nom, prenom, m) in rangs(c) { tr { td { (t) small.pt2 { (nom) " " (prenom) } } td.gd { (nom) } td.gd { (prenom) } td.gd { "1" } td.gd { (euros_facture(m)) } td { (euros_facture(m)) } } } }
            }
            div.bas {
                div { small { "Remarques :" } (remarques) @if let Some(i) = p.tampon { img src={"/image/" (i)} alt="Tampon"; } }
                dl { @for (k, v) in sommes { dt { (k) } dd.num { (euros_facture(*v)) } } }
            }
            p.tot { span { "Total :" } span.num { (euros_facture(total)) } }
            @if !c.mentions.is_empty() { p.mt { small { @for l in c.mentions.lines() { (l) br; } } } }
        }
    }
}
/// Numéro que prendra la prochaine facture.
async fn prochain(c: &mut sqlx::PgConnection) -> sqlx::Result<String> {
    let an = auj().year();
    let n: i32 = sqlx::query_scalar(&format!("SELECT {SUIVANT}")).bind(an).fetch_one(c).await?;
    Ok(format!("{an}-{n:04}"))
}
/// Suite des factures de l'année, ou de l'ancien outil si son dernier numéro est plus grand.
const SUIVANT: &str = "greatest(coalesce((SELECT max(rang) FROM facture WHERE annee = $1), 0), coalesce((SELECT facture_rang FROM reglages WHERE facture_annee = $1), 0)) + 1";
fn somme(c: &Contenu) -> i64 {
    c.personnes.iter().flat_map(|p| &p.lignes).map(|l| l.1).sum()
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Saisie {
    personne: Option<i64>,
    ids: Vec<i64>,
    choisi: Option<String>,
}
async fn vue(st: &Etat, cx: &Contexte, a: &Adherent, s: &Saisie, e: Option<&str>) -> Resultat<Markup> {
    let mut c = st.db.acquire().await?;
    let l = a_facturer(&mut c, cx, a.famille_id).await?;
    if l.is_empty() {
        return Ok(feuille("Nouvelle facture", None, None, html! { p.msg { "Tous les membres de cette famille ont déjà une facture pour " (cx.saison) "." } }));
    }
    // Première ouverture : toute la famille. Ensuite, seulement les cases cochées.
    let pris: Vec<&Adherent> = l.iter().filter(|a| s.choisi.is_none() || a.adhesion_id.is_some_and(|i| s.ids.contains(&i))).collect();
    let k = if pris.is_empty() { None } else { Some(preparer(&mut c, cx, &pris).await?) };
    let numero = prochain(&mut c).await?;
    let incomplet = k.as_ref().is_some_and(|k| k.adresse.is_empty());
    Ok(feuille("Nouvelle facture", Some("/factures"), e, html! {
        input type="hidden" name="personne" value=(a.id);
        input type="hidden" name="choisi" value="1";
        @if l.len() > 1 { h2 { "Sur la facture" } div.g { @for a in &l { label.f { span { (a.prenom) " " (a.nom) br; small { (euros(a.du)) } } input type="checkbox" name="ids" id={"i" (a.id)} value=(a.adhesion_id.unwrap_or(0)) checked[pris.iter().any(|x| x.id == a.id)] hx-get="/factures/nouvelle" hx-include="#fm" hx-trigger="change" hx-target="#dlg"; } } } }
        @else { @for a in &l { input type="hidden" name="ids" value=(a.adhesion_id.unwrap_or(0)); } }
        @if incomplet { p.msg.att role="note" { "L'adresse de l'association manque. Un administrateur doit la remplir dans Réglages, partie « Factures »." } }
        @if let Some(k) = &k { h2 { "Aperçu" } (papier(k, &format!("Facture : {numero}"), auj(), somme(k), html! {}, &[("Sous-total", somme(k))])) }
        button.p.esp disabled[k.is_none() || incomplet] { "Créer la facture" }
        p.foot { "Le numéro est attribué à la création. Ensuite, la facture ne se modifie plus. En cas d'erreur, un avoir l'annule." }
    }))
}
pub async fn nouvelle(State(st): State<Etat>, Query(s): Query<Saisie>) -> Resultat {
    let cx = Contexte::charger(&st.db).await?;
    if let Some(p) = s.personne {
        let a = un(&st.db, &cx, p).await?;
        return Ok(vue(&st, &cx, &a, &s, None).await?.into_response());
    }
    // Sans personne : choisir d'abord un adhérent sans facture.
    let deja: Vec<i64> = sqlx::query_scalar("SELECT fa.adhesion_id FROM facture_adhesion fa JOIN facture f ON f.id = fa.facture_id WHERE f.avoir_de IS NULL AND NOT EXISTS (SELECT 1 FROM facture v WHERE v.avoir_de = f.id)").fetch_all(&st.db).await?;
    let mut l = inscrits(&st.db, &cx).await?;
    l.retain(|a| a.adhesion_id.is_some_and(|i| !deja.contains(&i)));
    l.sort_by_key(|a| a.cle());
    Ok(feuille("Nouvelle facture", None, None, html! {
        label.s { (ic("chercher")) input type="search" data-chercher="#afact" placeholder="Nom ou prénom" aria-label="Rechercher" autocomplete="off"; }
        div.g.esp #afact {
            @for a in &l { button.r type="button" hx-get={"/factures/nouvelle?personne=" (a.id)} hx-target="#dlg" data-texte=(a.cle()) { (initiales(&a.prenom, &a.nom)) div { strong { (a.prenom) " " (a.nom) } small { (a.responsable) } } span.num { (euros(a.du)) } } }
            p.empty hidden[!l.is_empty()] { "Tout le monde a sa facture" }
        }
    }).into_response())
}

/// Numéros sans trou : le verrou est gardé jusqu'à l'enregistrement, et un échec ne consomme rien.
async fn inserer(c: &mut sqlx::PgConnection, famille: i64, saison: i64, total: i64, k: &Contenu, avoir_de: Option<i64>, auteur: i64) -> sqlx::Result<i64> {
    sqlx::query("SELECT 1 FROM reglages FOR UPDATE").execute(&mut *c).await?;
    let le = auj();
    sqlx::query_scalar(&format!("INSERT INTO facture (annee, rang, le, saison_id, famille_id, total, contenu, avoir_de, auteur_id) SELECT $1, {SUIVANT}, $2, $3, $4, $5, $6, $7, $8 RETURNING id"))
        .bind(le.year()).bind(le).bind(saison).bind(famille).bind(total).bind(Json(k)).bind(avoir_de).bind(auteur).fetch_one(c).await
}
pub async fn creer(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Form(s): Form<Saisie>) -> Resultat {
    let cx = Contexte::charger(&st.db).await?;
    let a = un(&st.db, &cx, s.personne.ok_or(Erreur::Introuvable)?).await?;
    let mut tx = st.db.begin().await?;
    sqlx::query("SELECT 1 FROM famille WHERE id = $1 FOR UPDATE").bind(a.famille_id).execute(&mut *tx).await?;
    let l = a_facturer(&mut tx, &cx, a.famille_id).await?;
    let pris: Vec<&Adherent> = l.iter().filter(|a| a.adhesion_id.is_some_and(|i| s.ids.contains(&i))).collect();
    // Double clic ou collègue plus rapide : rien n'est facturé deux fois.
    if pris.is_empty() || pris.len() != s.ids.len() {
        drop(tx);
        return Ok(a_corriger(vue(&st, &cx, &a, &Saisie { choisi: None, ..s }, Some("Choisissez au moins une personne sans facture.")).await?));
    }
    let k = preparer(&mut tx, &cx, &pris).await?;
    if k.adresse.is_empty() {
        drop(tx);
        return Ok(a_corriger(vue(&st, &cx, &a, &s, Some("L'adresse de l'association est obligatoire.")).await?));
    }
    let total = somme(&k);
    let id = inserer(&mut tx, a.famille_id, cx.saison_id, total, &k, None, u.id).await?;
    for a in &pris {
        sqlx::query("INSERT INTO facture_adhesion (facture_id, adhesion_id) VALUES ($1,$2)").bind(id).bind(a.adhesion_id).execute(&mut *tx).await?;
    }
    journal::ecrire(&mut tx, Some(u.id), "facture", "facture", Some(id), json!({"texte": euros(total)})).await?;
    tx.commit().await?;
    Ok(aller(&format!("/factures/{id}?m=facture")))
}

async fn une(st: &Etat, id: i64) -> Resultat<Facture> {
    sqlx::query_as(&format!("{FACTURE} WHERE f.id = $1")).bind(id).fetch_optional(&st.db).await?.ok_or(Erreur::Introuvable)
}
async fn reglements(st: &Etat, f: &Facture) -> sqlx::Result<Vec<(Paiement, i64)>> {
    let l: Vec<Paiement> = sqlx::query_as(&format!("{PAIEMENT} WHERE r.etat NOT IN ('annule','rejete') AND r.id IN (SELECT x.reglement_id FROM affectation x JOIN facture_adhesion fa ON fa.adhesion_id = x.adhesion_id WHERE fa.facture_id = $1) ORDER BY r.le, r.id")).bind(f.id).fetch_all(&st.db).await?;
    let parts: Vec<(i64, i64)> = sqlx::query_as("SELECT x.reglement_id, sum(x.centimes)::bigint FROM affectation x JOIN facture_adhesion fa ON fa.adhesion_id = x.adhesion_id WHERE fa.facture_id = $1 GROUP BY 1").bind(f.id).fetch_all(&st.db).await?;
    Ok(l.into_iter().map(|p| { let m = parts.iter().find(|x| x.0 == p.id).map_or(0, |x| x.1); (p, m) }).collect())
}
fn libelle_paiement(p: &Paiement) -> String {
    // Sans le numéro du chèque : il reste visible dans les paiements, pas sur la facture.
    format!("{}, reçu le {}", p.mode(), date(p.le))
}
pub async fn voir(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>, Query(d): Query<Demande>) -> Resultat {
    let f = une(&st, id).await?;
    let l = if f.avoir_de.is_none() { reglements(&st, &f).await? } else { vec![] };
    let s = f.statut();
    let actuel: i64 = sqlx::query_scalar("SELECT coalesce(sum(l.centimes), 0)::bigint FROM adhesion_ligne l JOIN facture_adhesion fa ON fa.adhesion_id = l.adhesion_id WHERE fa.facture_id = $1").bind(id).fetch_one(&st.db).await?;
    let cadre = Cadre::charger(&st, &u, "factures", d.m).await?;
    Ok(cadre.page(&f.titre(), html! {
        (retour("/factures", "Factures"))
        h1 { (f.titre()) } p { (f.etat()) } a.p.bt.esp href={"/factures/" (id) "/pdf"} download="" { "Télécharger le PDF" }
        button.p.sec.esp hx-get={"/factures/" (id) "/courriel"} hx-target="#dlg" { "Envoyer par e-mail" }
        @if let Some(e) = &f.courriel { p.foot { (match e.as_str() { "envoye" => "Déjà envoyée par e-mail.", "essai" => "Envoi simulé : essai, aucun e-mail n'est parti.", "echec" => "Le dernier envoi a échoué.", _ => "Envoi en cours." }) } }
        @if matches!(s, Statut::Acquittee | Statut::ARegler) && actuel != f.total { p.msg.att { "Le montant dû a changé depuis cette facture : " (euros(actuel)) " aujourd'hui. Faites un avoir, puis une nouvelle facture." } }
        div.esp {} (papier(&f.contenu, &format!("{} : {}", f.genre(), f.numero()), f.le, f.total, html! {
            @if matches!(s, Statut::Acquittee | Statut::ARegler) {
                @if s == Statut::Acquittee { p.acq { "Acquittée" } }
                @for (p, m) in &l { p { small { (libelle_paiement(p)) " : " (euros(*m)) } } }
            } @else if s == Statut::Annulee { p.acq { "Annulée par un avoir" } }
        }, &sommes(&f)))
        p.foot { "Créée par " (f.auteur) "." }
        @if let Some(v) = f.avoir_id { a.t.esp href={"/factures/" (v)} { "Voir l'avoir" (ic("suite")) } }
        @if let Some(o) = f.avoir_de { a.t.esp href={"/factures/" (o)} { "Voir la facture annulée" (ic("suite")) } }
        @if matches!(s, Statut::Acquittee | Statut::ARegler) && u.peut(Action::ModifierAdherents) { button.t.ko.esp hx-get={"/factures/" (id) "/avoir"} hx-target="#dlg" { "Annuler par un avoir" } }
    }).into_response())
}

fn vue_avoir(f: &Facture, e: Option<&str>) -> Markup {
    feuille("Avoir", Some(&format!("/factures/{}/avoir", f.id)), e, html! {
        p.msg { "L'avoir annule toute la facture " b { (f.numero()) } " de " (euros(f.total)) ". Vous pourrez ensuite en refaire une. Les paiements ne changent pas." }
        div.g { (champ("motif", "Motif", "", "text", true)) }
        p.foot { "Le motif est imprimé sur l'avoir." }
        button.p.rd.esp { "Créer l'avoir" }
    })
}
pub async fn demander_avoir(State(st): State<Etat>, Path(id): Path<i64>) -> Resultat {
    let f = une(&st, id).await?;
    if f.avoir_de.is_some() || f.avoir_id.is_some() {
        return Err(Erreur::Introuvable);
    }
    Ok(vue_avoir(&f, None).into_response())
}
#[derive(Deserialize)]
pub struct Motif {
    #[serde(default)]
    motif: String,
}
pub async fn avoir(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>, Form(m): Form<Motif>) -> Resultat {
    let motif: String = m.motif.trim().chars().filter(|c| !c.is_control()).take(200).collect();
    let mut tx = st.db.begin().await?;
    // Même verrou que la numérotation : deux avoirs simultanés sont impossibles.
    sqlx::query("SELECT 1 FROM reglages FOR UPDATE").execute(&mut *tx).await?;
    let f: Facture = sqlx::query_as(&format!("{FACTURE} WHERE f.id = $1")).bind(id).fetch_optional(&mut *tx).await?.ok_or(Erreur::Introuvable)?;
    if f.avoir_de.is_some() {
        return Err(Erreur::Introuvable);
    }
    if let Some(v) = f.avoir_id {
        return Ok(aller(&format!("/factures/{v}")));
    }
    if motif.is_empty() {
        return Ok(a_corriger(vue_avoir(&f, Some("Indiquez un motif."))));
    }
    let mut k = f.contenu.0.clone();
    k.personnes.iter_mut().flat_map(|p| &mut p.lignes).for_each(|l| l.1 = -l.1);
    k.motif = motif.clone();
    k.origine = f.numero();
    let (famille, saison): (i64, i64) = sqlx::query_as("SELECT famille_id, saison_id FROM facture WHERE id = $1").bind(id).fetch_one(&mut *tx).await?;
    let v = inserer(&mut tx, famille, saison, -f.total, &k, Some(id), u.id).await?;
    sqlx::query("INSERT INTO facture_adhesion (facture_id, adhesion_id) SELECT $1, adhesion_id FROM facture_adhesion WHERE facture_id = $2").bind(v).bind(id).execute(&mut *tx).await?;
    journal::ecrire(&mut tx, Some(u.id), "avoir", "facture", Some(v), json!({"texte": format!("annule la facture {}, motif : {motif}", f.numero())})).await?;
    tx.commit().await?;
    Ok(aller(&format!("/factures/{v}?m=avoir")))
}

fn sommes(f: &Facture) -> Vec<(&'static str, i64)> {
    let mut v = vec![("Sous-total", f.total)];
    if matches!(f.statut(), Statut::Acquittee | Statut::ARegler) {
        v.push(("Restant dû", (f.total - f.paye).max(0)));
    }
    v
}
async fn images(st: &Etat, f: &Facture) -> sqlx::Result<[Option<Image>; 2]> {
    let p = &f.contenu.presentation;
    let mut v = [None, None];
    for (i, id) in [p.logo, p.tampon].into_iter().enumerate() {
        if let Some(id) = id {
            v[i] = sqlx::query_scalar::<_, Vec<u8>>("SELECT png FROM image WHERE id = $1").bind(id).fetch_optional(&st.db).await?.and_then(|o| Image::lire(&o));
        }
    }
    Ok(v)
}
pub async fn image(State(st): State<Etat>, Path(id): Path<i64>) -> Resultat {
    let o: Vec<u8> = sqlx::query_scalar("SELECT png FROM image WHERE id = $1").bind(id).fetch_optional(&st.db).await?.ok_or(Erreur::Introuvable)?;
    Ok(([(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "private, max-age=86400")], o).into_response())
}
/// Pièce jointe, dessinée au moment de l'envoi.
pub async fn piece(st: &Etat, id: i64) -> anyhow::Result<crate::courrier::Piece> {
    let f: Facture = sqlx::query_as(&format!("{FACTURE} WHERE f.id = $1")).bind(id).fetch_one(&st.db).await?;
    let l = if f.avoir_de.is_none() { reglements(st, &f).await? } else { vec![] };
    Ok(crate::courrier::Piece { nom: f.fichier(), pdf: dessiner(&f, &l, images(st, &f).await?) })
}
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Message {
    envoi: String,
    a: String,
    objet: String,
    corps: String,
}
fn vue_courriel(st: &Etat, f: &Facture, m: &Message, e: Option<&str>) -> Markup {
    feuille("Envoyer par e-mail", Some(&format!("/factures/{}/courriel", f.id)), e, html! {
        input type="hidden" name="envoi" value=(m.envoi);
        (super::rappels::avis(st))
        div.g { (champ("a", "À", &m.a, "email", true)) (champ("objet", "Objet", &m.objet, "text", true)) }
        h2 { "Message" }
        textarea.haut name="corps" maxlength="5000" required aria-label="Message" { (m.corps) }
        p.foot { "Pièce jointe : " (f.fichier()) }
        button.p.esp disabled[!st.courrier.pret()] { "Envoyer" }
    })
}
pub async fn courriel(State(st): State<Etat>, Path(id): Path<i64>) -> Resultat {
    let f = une(&st, id).await?;
    let (a, responsable): (String, String) = sqlx::query_as("SELECT email, responsable FROM famille WHERE id = (SELECT famille_id FROM facture WHERE id = $1)").bind(id).fetch_one(&st.db).await?;
    let k = &f.contenu;
    let doc = if f.avoir_de.is_some() { "l'avoir" } else { "la facture" };
    let m = Message { envoi: crate::auth::jeton()[..32].into(), a, objet: format!("{}, {}", f.titre(), k.association), corps: format!("Bonjour {},\n\nVous trouverez ci-joint {doc} n° {} pour la saison {}.\n\nMerci,\n{}", if responsable.is_empty() { &k.client } else { &responsable }, f.numero(), k.saison, k.association) };
    Ok(vue_courriel(&st, &f, &m, None).into_response())
}
pub async fn envoyer_courriel(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>, Form(mut m): Form<Message>) -> Resultat {
    use super::rappels::texte;
    let f = une(&st, id).await?;
    m.objet = texte(&m.objet, 200).replace('\n', " ");
    m.corps = texte(&m.corps, 5000);
    let refuser = |e: &str| Ok(a_corriger(vue_courriel(&st, &f, &m, Some(e))));
    if !st.courrier.pret() {
        return refuser("L'envoi d'e-mails n'est pas configuré.");
    }
    let Some(a) = super::utilisateurs::email_valable(&m.a) else { return refuser("Cette adresse e-mail n'est pas valable.") };
    if m.objet.is_empty() || m.corps.is_empty() || m.envoi.len() != 32 {
        return refuser("Indiquez un objet et un message.");
    }
    let mut tx = st.db.begin().await?;
    let n: Option<i64> = sqlx::query_scalar("INSERT INTO courriel (famille_id, genre, facture_id, destinataire, objet, corps, auteur_id, envoi, rang) SELECT famille_id, 'facture', id, $2, $3, $4, $5, $6, 0 FROM facture WHERE id = $1 ON CONFLICT DO NOTHING RETURNING id")
        .bind(id).bind(&a).bind(&m.objet).bind(&m.corps).bind(u.id).bind(&m.envoi).fetch_optional(&mut *tx).await?;
    if n.is_some() {
        journal::ecrire(&mut tx, Some(u.id), "envoi", "facture", Some(id), json!({"texte": format!("à {a}")})).await?;
    }
    tx.commit().await?;
    tokio::spawn(crate::courrier::vider(st.clone()));
    Ok(aller("/courriels?m=courriels"))
}

pub async fn pdf(State(st): State<Etat>, Path(id): Path<i64>) -> Resultat {
    let f = une(&st, id).await?;
    let l = if f.avoir_de.is_none() { reglements(&st, &f).await? } else { vec![] };
    let nom = f.fichier();
    Ok(([(header::CONTENT_TYPE, "application/pdf".to_string()), (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{nom}\""))], dessiner(&f, &l, images(&st, &f).await?)).into_response())
}
fn teinte(t: &str) -> [f32; 3] {
    let n = u32::from_str_radix(t.trim_start_matches('#'), 16).unwrap_or(0x1d1d1f);
    [16, 8, 0].map(|d| (n >> d & 255) as f32 / 255.0)
}
/// Mêmes mesures que le modèle de tableur dont ces factures prennent la suite : A4, tout sur une page.
fn dessiner(f: &Facture, l: &[(Paiement, i64)], [logo, tampon]: [Option<Image>; 2]) -> Vec<u8> {
    const NOIR: [f32; 3] = [0.0; 3];
    const GRIS: [f32; 3] = [0.4; 3];
    const RAYURE: [f32; 3] = [0.937; 3];
    const H: f32 = 10.286; // hauteur d'une ligne
    const T: f32 = 6.367; // corps du texte courant
    const G: f32 = 101.34;
    const D: f32 = 493.64;
    let c = &f.contenu;
    let p = &c.presentation;
    let (nom, bleu, accent) = (teinte(&p.nom), teinte(&p.titre), teinte(&p.accent));
    let mut d = Document::default();
    // Les hauteurs se comptent depuis le haut de la page.
    let h = |y: f32| 842.0 - y;
    d.rectangle(50.0, h(63.9), 495.3, 10.3, bleu);
    d.chemin(&[(50.0, h(53.6)), (545.3, h(53.6)), (545.3, h(724.0)), (50.0, h(724.0)), (50.0, h(53.4))], 0.6, NOIR);
    if let Some(i) = logo {
        d.image(i, 540.0, h(66.0), (148.6, 81.4));
    }
    d.texte_ajuste(G, h(87.66), &c.association, 12.735, false, nom, 285.0, false);
    let mut y = 99.24;
    for (k, v) in coordonnees(c).into_iter().take(8) {
        d.texte_droite(147.4, h(y), k, T, true, NOIR);
        d.texte_ajuste(150.81, h(y), &v, T, false, GRIS, 235.0, false);
        y += H;
    }
    // Quatre lignes de coordonnées sur le modèle ; au-delà, la suite descend d'autant.
    y = (y + 13.68).max(154.06);
    d.texte(G, h(y), &format!("{} : {}", f.genre(), f.numero()), 21.01, true, bleu);
    y += 13.98;
    d.texte(G, h(y), &format!("Créé{} le {}", if f.avoir_de.is_some() { "" } else { "e" }, date(f.le)), 7.641, true, accent);
    if !c.origine.is_empty() {
        for t in d.lignes(&format!("Annule la facture {}. Motif : {}", c.origine, c.motif), T, 390.0) {
            y += 8.6;
            d.texte(G, h(y), &t, T, false, GRIS);
        }
    }
    y += 21.55;
    d.texte(G, h(y), &format!("{} pour", f.genre()), 7.641, true, [0.263; 3]);
    y += 10.54;
    let client = client(c);
    for (i, t) in client.iter().take(8).enumerate() {
        d.texte_ajuste(G, h(y + i as f32 * H), t, T, false, GRIS, 300.0, false);
    }
    y += client.len().clamp(4, 8) as f32 * H + 21.3;
    // Bas du cadre, mesuré avant le tableau
    let mentions = {
        let v: Vec<String> = c.mentions.lines().flat_map(|t| d.lignes(t, T, D - G)).collect();
        if v.len() > 14 { d.lignes(&c.mentions.lines().collect::<Vec<_>>().join(" "), T, D - G) } else { v }
    };
    let haut_mentions = 716.0 - mentions.len() as f32 * 7.8;
    const VUS: usize = 12;
    let mut remarques: Vec<String> = match f.statut() {
        Statut::Acquittee => vec!["Acquittée".into()],
        Statut::Annulee => vec!["Facture annulée par un avoir".into()],
        _ => vec![],
    };
    if matches!(f.statut(), Statut::Acquittee | Statut::ARegler) {
        let n = if l.len() > VUS { VUS - 1 } else { l.len() };
        remarques.extend(l[..n].iter().map(|(p, m)| format!("{} : {}", libelle_paiement(p), euros_facture(*m))));
        if l.len() > n {
            remarques.push(format!("Et {} autres règlements : {}", l.len() - n, euros_facture(l[n..].iter().map(|x| x.1).sum())));
        }
    }
    let pied = (remarques.len() as f32 * 8.2 + 12.0).max(45.0);
    // Tableau : cinq lignes au moins, resserrées seulement si une famille ne tient pas
    let colonnes = [(295.78, "Nom"), (345.32, "Prénom"), (394.72, "Qté"), (444.17, "Prix unitaire"), (D, "Prix total")];
    d.texte(G, h(y), "Description", 7.641, true, bleu);
    for (x, t) in colonnes {
        d.texte_droite(x, h(y), t, 7.641, true, bleu);
    }
    y += 2.54;
    let rangs = rangs(c);
    let n = rangs.len().max(5);
    let hl = ((haut_mentions - pied - 8.0 - y) / n as f32).min(H);
    let corps = T * hl / H;
    for i in 0..n {
        if i % 2 == 0 {
            d.rectangle(99.53, h(y + hl), 396.2, hl, RAYURE);
        }
        if let Some((t, a, b, m)) = rangs.get(i) {
            let base = h(y + hl * 0.778);
            d.texte_ajuste(G, base, t, corps, false, NOIR, 150.0, false);
            let m = euros_facture(*m);
            for ((x, _), (t, max)) in colonnes.into_iter().zip([(a.as_str(), (295.78 - G - 6.0 - mesurer(t, corps, false).min(150.0)).max(40.0)), (b, 47.0), ("1", 40.0), (&m, 47.0), (&m, 47.0)]) {
                d.texte_ajuste(x, base, t, corps, false, if x == D { GRIS } else { NOIR }, max, true);
            }
        }
        y += hl;
    }
    y += 8.0;
    d.texte(G, h(y), "Remarques :", T, false, [0.6; 3]);
    for (i, t) in remarques.iter().enumerate() {
        d.texte_ajuste(G, h(y + 9.0 + i as f32 * 8.2), t, T, false, GRIS, 150.0, false);
    }
    if let Some(i) = tampon {
        d.image(i, 356.0, h(y - 6.2), (102.0, 34.0));
    }
    for (i, (k, v)) in sommes(f).into_iter().enumerate() {
        d.texte_droite(444.17, h(y + i as f32 * H), k, T, false, bleu);
        d.texte_droite(D, h(y + i as f32 * H), &euros_facture(v), T, i == 0, NOIR);
    }
    d.texte_droite(394.68, h(y + 26.13), "Total :", 12.735, true, accent);
    d.texte_droite(D, h(y + 26.13), &euros_facture(f.total), 12.735, true, accent);
    for (i, t) in mentions.iter().enumerate() {
        d.texte(G, h(haut_mentions + i as f32 * 7.8), t, T, false, GRIS);
    }
    debug_assert_eq!(d.nombre_de_pages(), 1);
    d.finir(&f.titre())
}

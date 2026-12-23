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
use crate::metier::{euros, trouve};
use crate::pdf::{Document, DROITE, GAUCHE};
use crate::vues::{Cadre, a_corriger, aller, champ, date, feuille, ic, initiales, retour};
use crate::{Etat, journal};

#[derive(Clone, Serialize, Deserialize)]
struct Personne {
    nom: String,
    lignes: Vec<(String, i64)>,
}
/// Tout ce qui est imprimé, copié le jour de la création.
#[derive(Clone, Serialize, Deserialize)]
struct Contenu {
    association: String,
    adresse: String,
    identifiant: String,
    contact: String,
    mentions: String,
    client: String,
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
    fn fichier(&self) -> String {
        format!("{}-{}.pdf", if self.avoir_de.is_some() { "avoir" } else { "facture" }, self.numero())
    }
    fn titre(&self) -> String {
        format!("{} {}", if self.avoir_de.is_some() { "Avoir" } else { "Facture" }, self.numero())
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
        div.ttl { h1 { "Factures" } button.rd2 hx-get="/factures/nouvelle" hx-target="#dlg" aria-label="Nouvelle facture" { (ic("ajouter")) } }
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
    let (association, adresse, identifiant, contact, mentions): (String, String, String, String, String) = sqlx::query_as("SELECT nom, adresse, identifiant, contact, mentions FROM reglages").fetch_one(&mut *c).await?;
    let a = l.first().ok_or(Erreur::Introuvable)?;
    let mut personnes = vec![];
    for a in l {
        let lignes = sqlx::query_as("SELECT libelle, centimes FROM adhesion_ligne WHERE adhesion_id = $1 ORDER BY genre, id").bind(a.adhesion_id).fetch_all(&mut *c).await?;
        personnes.push(Personne { nom: format!("{} {}", a.prenom, a.nom), lignes });
    }
    Ok(Contenu {
        association, adresse, identifiant, contact, mentions,
        client: if a.responsable.is_empty() { format!("{} {}", a.prenom, a.nom) } else { a.responsable.clone() },
        client_adresse: [a.adresse.clone(), format!("{} {}", a.code_postal, a.ville)].iter().map(|x| x.trim()).filter(|x| !x.is_empty()).collect::<Vec<_>>().join("\n"),
        saison: cx.saison.clone(),
        personnes,
        motif: String::new(),
        origine: String::new(),
    })
}
fn papier(c: &Contenu, titre: &str, le: NaiveDate, total: i64, pied: Markup) -> Markup {
    let lignes = |t: &str| html! { @for l in t.lines() { (l) br; } };
    html! {
        div.pap {
            h3 { (titre) } small { "Le " (date(le)) ", saison " (c.saison) @if !c.origine.is_empty() { br; "Annule la facture " (c.origine) ". Motif : " (c.motif) } }
            div.c2 {
                div { b { (c.association) } br; (lignes(&c.adresse)) small { (lignes(&c.identifiant)) (lignes(&c.contact)) } }
                div { small { "Pour" } br; b { (c.client) } br; (lignes(&c.client_adresse)) }
            }
            @for p in &c.personnes {
                @if c.personnes.len() > 1 || p.nom != c.client { div.l { b { (p.nom) } } }
                @for (t, m) in &p.lignes { div.l { span { (t) } span.num { (euros(*m)) } } }
            }
            div.l.tt { span { "Total" } span.num { (euros(total)) } }
            (pied)
            @if !c.mentions.is_empty() { p.mt { small { (lignes(&c.mentions)) } } }
        }
    }
}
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
    let incomplet = k.as_ref().is_some_and(|k| k.adresse.is_empty());
    Ok(feuille("Nouvelle facture", Some("/factures"), e, html! {
        input type="hidden" name="personne" value=(a.id);
        input type="hidden" name="choisi" value="1";
        @if l.len() > 1 { h2 { "Sur la facture" } div.g { @for a in &l { label.f { span { (a.prenom) " " (a.nom) br; small { (euros(a.du)) } } input type="checkbox" name="ids" id={"i" (a.id)} value=(a.adhesion_id.unwrap_or(0)) checked[pris.iter().any(|x| x.id == a.id)] hx-get="/factures/nouvelle" hx-include="#fm" hx-trigger="change" hx-target="#dlg"; } } } }
        @else { @for a in &l { input type="hidden" name="ids" value=(a.adhesion_id.unwrap_or(0)); } }
        @if incomplet { p.msg.att role="note" { "L'adresse de l'association manque. Un administrateur doit la remplir dans Réglages, partie « Factures »." } }
        @if let Some(k) = &k { h2 { "Aperçu" } (papier(k, "Facture", auj(), somme(k), html! {})) }
        button.p.esp disabled[k.is_none() || incomplet] { "Créer la facture" }
        p.foot { "Une facture créée ne se modifie plus et garde son numéro. En cas d'erreur, un avoir l'annule." }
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
    sqlx::query_scalar("INSERT INTO facture (annee, rang, le, saison_id, famille_id, total, contenu, avoir_de, auteur_id) SELECT $1, coalesce(max(rang), 0) + 1, $2, $3, $4, $5, $6, $7, $8 FROM facture WHERE annee = $1 RETURNING id")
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
    format!("{}{}, reçu le {}", p.mode(), if p.numero.is_empty() { String::new() } else { format!(" n° {}", p.numero) }, date(p.le))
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
        div.esp {} (papier(&f.contenu, &f.titre(), f.le, f.total, html! { @if matches!(s, Statut::Acquittee | Statut::ARegler) {
            @for (p, m) in &l { div.l { small { (libelle_paiement(p)) } small.num { (euros(*m)) } } }
            div.l { b { (if s == Statut::Acquittee { "Acquittée" } else { "Reste à régler" }) } @if s == Statut::ARegler { b.num { (euros(f.total - f.paye)) } } }
        } }))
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

/// Pièce jointe, dessinée au moment de l'envoi.
pub async fn piece(st: &Etat, id: i64) -> anyhow::Result<crate::courrier::Piece> {
    let f: Facture = sqlx::query_as(&format!("{FACTURE} WHERE f.id = $1")).bind(id).fetch_one(&st.db).await?;
    let l = if f.avoir_de.is_none() { reglements(st, &f).await? } else { vec![] };
    Ok(crate::courrier::Piece { nom: f.fichier(), pdf: dessiner(&f, &l) })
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
    let a: String = sqlx::query_scalar("SELECT email FROM famille WHERE id = (SELECT famille_id FROM facture WHERE id = $1)").bind(id).fetch_one(&st.db).await?;
    let k = &f.contenu;
    let doc = if f.avoir_de.is_some() { "l'avoir" } else { "la facture" };
    let m = Message { envoi: crate::auth::jeton()[..32].into(), a, objet: format!("{}, {}", f.titre(), k.association), corps: format!("Bonjour {},\n\nVous trouverez ci-joint {doc} n° {} pour la saison {}.\n\nMerci,\n{}", k.client, f.numero(), k.saison, k.association) };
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
    Ok(([(header::CONTENT_TYPE, "application/pdf".to_string()), (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{nom}\""))], dessiner(&f, &l)).into_response())
}
fn dessiner(f: &Facture, l: &[(Paiement, i64)]) -> Vec<u8> {
    let c = &f.contenu;
    let mut d = Document::default();
    let haut = d.y;
    d.bloc(GAUCHE, 260.0, &c.association, 14.0, true);
    d.bloc(GAUCHE, 260.0, &c.adresse, 10.0, false);
    d.bloc(GAUCHE, 260.0, &c.identifiant, 9.0, false);
    d.bloc(GAUCHE, 260.0, &c.contact, 9.0, false);
    let bas = d.y;
    d.y = haut - 60.0;
    d.bloc(340.0, DROITE - 340.0, &c.client, 11.0, true);
    d.bloc(340.0, DROITE - 340.0, &c.client_adresse, 10.0, false);
    d.y = d.y.min(bas) - 34.0;
    d.bloc(GAUCHE, 495.0, &f.titre(), 20.0, true);
    d.bloc(GAUCHE, 495.0, &format!("Le {}, saison {}", date(f.le), c.saison), 10.0, false);
    if !c.origine.is_empty() {
        d.bloc(GAUCHE, 495.0, &format!("Annule la facture {}. Motif : {}", c.origine, c.motif), 10.0, false);
    }
    d.y -= 14.0;
    for p in &c.personnes {
        d.place(44.0);
        d.trait_(0.5);
        d.y -= 16.0;
        d.bloc(GAUCHE, 495.0, &p.nom, 11.0, true);
        for (t, m) in &p.lignes {
            d.place(16.0);
            d.a_droite(&euros(*m), 11.0, false);
            d.bloc(GAUCHE + 10.0, 380.0, t, 11.0, false);
        }
        d.y -= 4.0;
    }
    d.place(60.0);
    d.trait_(1.5);
    d.y -= 20.0;
    d.ecrire(GAUCHE, "Total", 13.0, true);
    d.a_droite(&euros(f.total), 13.0, true);
    d.y -= 26.0;
    if matches!(f.statut(), Statut::Acquittee | Statut::ARegler) {
        for (p, m) in l {
            d.place(15.0);
            d.a_droite(&euros(*m), 10.0, false);
            d.bloc(GAUCHE, 380.0, &libelle_paiement(p), 10.0, false);
        }
        d.y -= 6.0;
        d.place(18.0);
        if f.statut() == Statut::Acquittee {
            d.ecrire(GAUCHE, "Acquittée", 12.0, true);
        } else {
            d.ecrire(GAUCHE, &format!("Reste à régler au {}", date(auj())), 12.0, true);
            d.a_droite(&euros(f.total - f.paye), 12.0, true);
        }
        d.y -= 30.0;
    } else if f.statut() == Statut::Annulee {
        d.bloc(GAUCHE, 495.0, "Facture annulée par un avoir", 12.0, true);
    }
    d.bloc(GAUCHE, 495.0, &c.mentions, 9.0, false);
    d.finir(&f.titre())
}

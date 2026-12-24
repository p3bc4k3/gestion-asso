//! Certificats et attestations : dépôt par la famille ou le bureau, vérification, conservation.
use axum::extract::{Extension, Multipart, Path, State};
use axum::http::{HeaderMap, header};
use axum::response::IntoResponse;
use axum_extra::extract::Form;
use chrono::{DateTime, Local, NaiveDate, Utc};
use maud::{Markup, html};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use sqlx::types::Json;

use super::adherents::{ADHERENT, Adherent, Contexte, auj, un};
use crate::auth::{empreinte, jeton, noter_essai};
use crate::droits::{Action, Utilisateur};
use crate::erreurs::{Erreur, Resultat};
use crate::metier::{age, normaliser};
use crate::vues::{a_corriger, aller, feuille, ic, page_simple};
use crate::{Etat, journal};

pub const TAILLE_MAX: usize = 8 * 1024 * 1024;
/// Le fichier, plus l'habillage du formulaire.
pub const ENVOI_MAX: usize = TAILLE_MAX + 64 * 1024;
const FICHIERS_MAX: i64 = 4;
const NATURES: [&str; 2] = ["Certificat", "Attestation"];

#[derive(Clone, sqlx::FromRow)]
pub struct Document {
    pub id: i64,
    pub personne_id: Option<i64>,
    pub rang: Option<i32>,
    pub nature: String,
    pub etat: String,
    pub mime: String,
    pub depose_le: DateTime<Utc>,
    pub par: Option<String>,
    pub saison: String,
}
/// Jamais le contenu : il ne sort que par `ouvrir`.
const DOCUMENT: &str = "SELECT d.id, d.personne_id, d.rang, d.nature, d.etat, d.mime, d.depose_le, u.nom AS par, s.libelle AS saison FROM document d JOIN saison s ON s.id = d.saison_id LEFT JOIN utilisateur u ON u.id = d.depose_par";
impl Document {
    fn quand(&self) -> String {
        self.depose_le.with_timezone(&Local).format("%d/%m/%Y").to_string()
    }
    /// Une photo s'affiche directement, un PDF s'ouvre à côté.
    pub fn vue(&self) -> Markup {
        html! { a.piece href={"/documents/" (self.id)} target="_blank" rel="noopener" {
            @if self.mime == "application/pdf" { span.r { div { strong { (self.nature) } small { "Fichier PDF déposé le " (self.quand()) } } span.t { "Ouvrir" } } }
            @else { img src={"/documents/" (self.id)} alt={(self.nature) " déposé le " (self.quand())}; }
        } }
    }
}
pub async fn de_la_personne(st: &Etat, id: i64) -> sqlx::Result<Vec<Document>> {
    sqlx::query_as(&format!("{DOCUMENT} WHERE d.personne_id = $1 ORDER BY s.annee DESC, d.id")).bind(id).fetch_all(&st.db).await
}
pub async fn de_la_demande(st: &Etat, id: i64) -> sqlx::Result<Vec<Document>> {
    sqlx::query_as(&format!("{DOCUMENT} WHERE d.demande_id = $1 ORDER BY d.id")).bind(id).fetch_all(&st.db).await
}

/// Le type vient du contenu, jamais du nom ni de ce qu'annonce le navigateur.
fn mime(o: &[u8]) -> Option<&'static str> {
    if o.starts_with(b"%PDF-") {
        Some("application/pdf")
    } else if o.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if o.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else {
        None
    }
}
struct Envoi {
    nature: String,
    mime: &'static str,
    contenu: Vec<u8>,
}
/// La personne visée est connue même quand le fichier est refusé : l'erreur s'affiche au bon endroit.
async fn lire(m: Multipart) -> (i64, Result<Envoi, String>) {
    let mut qui = -1;
    let r = lire_dans(m, &mut qui, &mut Declare::default()).await;
    (qui, r)
}
async fn lire_dans(mut m: Multipart, qui: &mut i64, d: &mut Declare) -> Result<Envoi, String> {
    let (mut nature, mut contenu) = (String::new(), vec![]);
    let lourd = |_| "Ce fichier est trop lourd : 8 Mo au plus. Essayez plutôt une photo.".to_string();
    while let Some(c) = m.next_field().await.map_err(lourd)? {
        match c.name() {
            Some("qui") => *qui = c.text().await.map_err(lourd)?.parse().unwrap_or(-1),
            Some("nature") => nature = c.text().await.map_err(lourd)?,
            Some("fichier") => contenu = c.bytes().await.map_err(lourd)?.to_vec(),
            Some(k @ ("prenom" | "nom" | "naissance" | "contact" | "site")) => {
                let k = k.to_string();
                let v: String = c.text().await.map_err(lourd)?.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| !c.is_control()).take(120).collect();
                *match k.as_str() { "prenom" => &mut d.prenom, "nom" => &mut d.nom, "naissance" => &mut d.naissance, "contact" => &mut d.contact, _ => &mut d.piege } = v;
            }
            _ => {}
        }
    }
    if contenu.is_empty() {
        return Err("Choisissez une photo ou un fichier PDF.".into());
    }
    if contenu.len() > TAILLE_MAX {
        return Err("Ce fichier est trop lourd : 8 Mo au plus. Essayez plutôt une photo.".into());
    }
    if !NATURES.contains(&nature.as_str()) {
        return Err("Indiquez s'il s'agit d'un certificat ou d'une attestation.".into());
    }
    let mime = mime(&contenu).ok_or("Ce type de fichier n'est pas accepté. Prenez une photo, ou choisissez un PDF.")?;
    Ok(Envoi { nature, mime, contenu })
}
/// Certificat ou attestation, puis le fichier.
fn champs(nature: &str) -> Markup {
    html! {
        fieldset.seg { legend.cache { "Type de document" } @for n in NATURES { label { input type="radio" name="nature" value=(n) checked[n == nature]; span { (n) } } } }
        label.fichier { (ic("export")) span { "Photo ou PDF" } input type="file" name="fichier" required accept="image/*,application/pdf" data-photo=""; }
    }
}

// ---- Lien personnel, sans compte ----
#[derive(Clone, Copy)]
pub enum Cible {
    Famille(i64),
    Demande(i64),
}
/// Le lien permet de déposer, jamais de relire. Seule son empreinte est gardée.
pub async fn creer_lien(c: &mut PgConnection, cible: Cible) -> sqlx::Result<String> {
    let j = jeton();
    let (f, d) = match cible {
        Cible::Famille(f) => (Some(f), None),
        Cible::Demande(d) => (None, Some(d)),
    };
    sqlx::query("DELETE FROM lien_depot WHERE expire_le < now()").execute(&mut *c).await?;
    sqlx::query("INSERT INTO lien_depot (empreinte, famille_id, demande_id) VALUES ($1,$2,$3)").bind(empreinte(&j)).bind(f).bind(d).execute(c).await?;
    Ok(j)
}
struct Personne {
    /// Personne, ou place dans la demande.
    qui: i64,
    nom: String,
    recu: bool,
    attente: i64,
}
async fn cible(c: &mut PgConnection, j: &str) -> sqlx::Result<Option<Cible>> {
    let l: Option<(Option<i64>, Option<i64>)> = sqlx::query_as("SELECT famille_id, demande_id FROM lien_depot WHERE empreinte = $1 AND expire_le > now()").bind(empreinte(j)).fetch_optional(c).await?;
    Ok(l.and_then(|(f, d)| f.map(Cible::Famille).or(d.map(Cible::Demande))))
}
async fn personnes(c: &mut PgConnection, cible: Cible) -> sqlx::Result<Vec<Personne>> {
    let l: Vec<(i64, String, bool, i64)> = match cible {
        Cible::Famille(f) => sqlx::query_as("SELECT p.id, p.prenom || ' ' || p.nom, a.doc_type IS NOT NULL, (SELECT count(*) FROM document d WHERE d.personne_id = p.id AND d.saison_id = a.saison_id AND d.etat = 'attente') FROM personne p JOIN adhesion a ON a.personne_id = p.id AND a.saison_id = (SELECT saison_id FROM reglages) WHERE p.famille_id = $1 ORDER BY p.naissance").bind(f).fetch_all(c).await?,
        Cible::Demande(d) => sqlx::query_as("SELECT m.rang - 1, (m.v->>'prenom') || ' ' || (m.v->>'nom'), false, (SELECT count(*) FROM document x WHERE x.demande_id = d.id AND x.rang = m.rang - 1) FROM demande d, jsonb_array_elements(d.contenu->'membres') WITH ORDINALITY m(v, rang) WHERE d.id = $1 AND d.etat = 'attente' ORDER BY m.rang").bind(d).fetch_all(c).await?,
    };
    Ok(l.into_iter().map(|(qui, nom, recu, attente)| Personne { qui, nom, recu, attente }).collect())
}
fn vue_depot(j: &str, l: &[Personne], fait: Option<&str>, e: Option<(i64, &str)>) -> Markup {
    let formulaire = |p: &Personne| html! {
        form hx-post={"/depot/" (j)} hx-encoding="multipart/form-data" hx-target="#depots" hx-swap="outerHTML" hx-disabled-elt="find button.p" {
            input type="hidden" name="qui" value=(p.qui);
            (champs("Certificat"))
            button.p { "Déposer pour " (p.nom) }
        }
    };
    html! { div #depots {
        @if let Some(p) = fait { p.msg.ok role="status" { "Document déposé pour " (p) ". Le bureau va le vérifier." } }
        @for p in l {
            section.qui {
            h2 { small { "Certificat ou attestation de" } (p.nom) }
            @if let Some((_, e)) = e.filter(|e| e.0 == p.qui) { p.msg.ko role="alert" { (e) } }
            @if p.recu { div.g { div.r { div { "Document reçu et vérifié" } span.ok { (ic("ok")) } } } }
            @else if p.attente > 0 {
                div.g { div.r { div { "Déposé, en cours de vérification" br; small { (p.attente) " fichier" @if p.attente > 1 { "s" } } } span.ok { (ic("ok")) } } }
                @if p.attente < FICHIERS_MAX { details.plus open[e.is_some_and(|e| e.0 == p.qui)] { summary { "Ajouter une page ou un autre document" } (formulaire(p)) } }
            }
            @else { (formulaire(p)) }
            }
        }
        @if l.is_empty() { p.msg { "Il n'y a pas de document à fournir pour le moment." } }
        a.t.esp href="/inscription/quitter?fini=1" { "Terminer" }
    } }
}
fn mentions(ans: i32) -> Markup {
    html! {
        p.foot { "Pour une attestation de santé, déposez seulement l'attestation signée, pas les réponses au questionnaire." }
        p.foot { "Le document est lu uniquement par les personnes du bureau autorisées à voir les informations de santé. Il est effacé après " (ans) " an" @if ans > 1 { "s" } ". Vous pouvez demander à le faire supprimer avant." }
    }
}
fn perime() -> axum::response::Response {
    (axum::http::StatusCode::NOT_FOUND, page_simple("Lien expiré", html! { p.sub { "Ce lien de dépôt n'est plus valable. Demandez-en un nouveau à l'association." } })).into_response()
}
pub async fn page(State(st): State<Etat>, Path(j): Path<String>) -> Resultat {
    let mut c = st.db.acquire().await?;
    let Some(k) = cible(&mut c, &j).await? else { return Ok(perime()) };
    let l = personnes(&mut c, k).await?;
    let nom: String = sqlx::query_scalar("SELECT nom FROM reglages").fetch_one(&mut *c).await?;
    Ok(page_simple("Certificat ou attestation", html! {
        p.sub { (nom) }
        @if !st.cookie_sur { p.msg.ko { "Ceci est un essai. Ne déposez pas de vrai document." } }
        p { "Un document par personne. Prenez-le en photo, bien à plat et entier, ou choisissez un PDF." }
        (vue_depot(&j, &l, None, None))
        (mentions(super::inscriptions::options(&st).await?.conservation))
    }).into_response())
}
pub async fn deposer(State(st): State<Etat>, Path(j): Path<String>, m: Result<Multipart, axum::extract::multipart::MultipartRejection>) -> Resultat {
    // Le lien est vérifié avant de lire le fichier.
    let Some(k) = cible(&mut *st.db.acquire().await?, &j).await? else { return Ok(perime()) };
    let Ok(m) = m else { return Err(Erreur::Introuvable) };
    if !noter_essai(&st.db, &format!("depot:{j}"), 40).await? {
        let l = personnes(&mut *st.db.acquire().await?, k).await?;
        let q = l.first().map_or(0, |p| p.qui);
        return Ok(a_corriger(vue_depot(&j, &l, None, Some((q, "Trop d'envois pour le moment. Réessayez dans 15 minutes.")))));
    }
    let (qui, envoi) = lire(m).await;
    let mut tx = st.db.begin().await?;
    // Relu sous verrou : le bureau peut accepter la demande pendant l'envoi.
    let ligne: Option<(Option<i64>, Option<i64>)> = sqlx::query_as("SELECT famille_id, demande_id FROM lien_depot WHERE empreinte = $1 AND expire_le > now() FOR UPDATE").bind(empreinte(&j)).fetch_optional(&mut *tx).await?;
    let avant = match k { Cible::Famille(f) => (Some(f), None), Cible::Demande(d) => (None, Some(d)) };
    let Some(ligne) = ligne else { return Ok(perime()) };
    let k = ligne.0.map(Cible::Famille).or(ligne.1.map(Cible::Demande)).ok_or(Erreur::Introuvable)?;
    let l = personnes(&mut tx, k).await?;
    let refuser = |q: i64, e: &str| Ok(a_corriger(vue_depot(&j, &l, None, Some((q, e)))));
    let premier = l.first().map_or(0, |p| p.qui);
    if ligne != avant {
        return refuser(premier, "L'inscription vient d'être validée. Choisissez le document à nouveau.");
    }
    let x = match envoi {
        Ok(x) => x,
        Err(e) => return refuser(if l.iter().any(|p| p.qui == qui) { qui } else { premier }, &e),
    };
    let p = l.iter().find(|p| p.qui == qui).ok_or(Erreur::Introuvable)?;
    if p.recu || p.attente >= FICHIERS_MAX {
        return refuser(p.qui, "Le bureau a déjà ce qu'il faut pour cette personne.");
    }
    let (personne, demande, rang) = match k { Cible::Famille(_) => (Some(p.qui), None, None), Cible::Demande(d) => (None, Some(d), Some(p.qui as i32)) };
    sqlx::query("INSERT INTO document (saison_id, personne_id, demande_id, rang, nature, mime, contenu) SELECT coalesce((SELECT saison_id FROM demande WHERE id = $2), r.saison_id), $1, $2, $3, $4, $5, $6 FROM reglages r")
        .bind(personne).bind(demande).bind(rang).bind(&x.nature).bind(x.mime).bind(&x.contenu).execute(&mut *tx).await?;
    if let Some(p) = personne {
        journal::ecrire(&mut tx, None, "document_depose", "documents", Some(p), json!({"texte": "par la famille"})).await?;
    }
    let prenom = p.nom.clone();
    let l = personnes(&mut tx, k).await?;
    tx.commit().await?;
    Ok(vue_depot(&j, &l, Some(&prenom), None).into_response())
}

// ---- Bureau ----
pub fn adresse(st: &Etat, h: &HeaderMap, chemin: &str) -> String {
    let t = |n: &str| h.get(n).and_then(|v| v.to_str().ok());
    let https = st.cookie_sur || t("x-forwarded-proto") == Some("https");
    format!("{}://{}{chemin}", if https { "https" } else { "http" }, t("host").unwrap_or(""))
}
pub async fn ouvrir(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>) -> Resultat {
    let mut tx = st.db.begin().await?;
    let d: Option<(String, Vec<u8>, Option<i64>)> = sqlx::query_as("SELECT mime, contenu, personne_id FROM document WHERE id = $1").bind(id).fetch_optional(&mut *tx).await?;
    let (mime, contenu, personne) = d.ok_or(Erreur::Introuvable)?;
    // Afficher puis agrandir la même photo ne compte qu'une fois.
    let deja: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM journal WHERE auteur_id = $1 AND action = 'consultation' AND objet = 'documents' AND details->>'fichier' = $2 AND le > now() - interval '10 minutes')").bind(u.id).bind(id.to_string()).fetch_one(&mut *tx).await?;
    if !deja {
        journal::ecrire(&mut tx, Some(u.id), "consultation", "documents", personne, json!({"fichier": id})).await?;
    }
    tx.commit().await?;
    let nom = format!("document-{id}.{}", match mime.as_str() { "application/pdf" => "pdf", "image/png" => "png", _ => "jpg" });
    Ok(([(header::CONTENT_TYPE, mime), (header::CONTENT_DISPOSITION, format!("inline; filename=\"{nom}\""))], contenu).into_response())
}
fn vue_verifier(a: &Adherent, l: &[Document], nature: &str, e: Option<&str>) -> Markup {
    let url = format!("/adherents/{}/documents", a.id);
    feuille("Document à vérifier", Some(&url), e, html! {
        p.msg { (a.prenom) " " (a.nom) ", né(e) le " (crate::vues::date(a.naissance)) }
        @for d in l { input type="hidden" name="ids" value=(d.id); (d.vue()) }
        p.foot { "Vérifiez le nom, la date et la signature." }
        fieldset.seg { legend.cache { "Type" } @for n in NATURES { label { input type="radio" name="nature" value=(n) checked[n == nature]; span { (n) } } } }
        button.p.esp { "Accepter" }
        button.t.ko type="button" hx-post={(url) "/refuser"} hx-target="#dlg" hx-confirm={"Refuser et effacer ce qui a été déposé pour " (a.prenom) " ? Pensez à prévenir la famille."} { "Refuser et effacer" }
    })
}
fn en_attente(l: Vec<Document>, c: &Contexte) -> Vec<Document> {
    l.into_iter().filter(|d| d.etat == "attente" && d.saison == c.saison).collect()
}
pub async fn verifier(State(st): State<Etat>, Path(id): Path<i64>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let a = un(&st.db, &c, id).await?;
    let l = en_attente(de_la_personne(&st, id).await?, &c);
    let nature = l.last().ok_or(Erreur::Introuvable)?.nature.clone();
    Ok(vue_verifier(&a, &l, &nature, None).into_response())
}
#[derive(Deserialize)]
pub struct Decision {
    #[serde(default)]
    ids: Vec<i64>,
    #[serde(default)]
    nature: String,
}
pub async fn accepter(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>, Form(q): Form<Decision>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let a = un(&st.db, &c, id).await?;
    let adhesion = a.adhesion_id.ok_or(Erreur::Introuvable)?;
    if !NATURES.contains(&q.nature.as_str()) {
        return Err(Erreur::Introuvable);
    }
    let mut tx = st.db.begin().await?;
    // Seulement les fichiers affichés : un dépôt arrivé entre-temps reste à vérifier.
    let n = sqlx::query("UPDATE document SET etat = 'accepte', nature = $1 WHERE id = ANY($2) AND personne_id = $3 AND saison_id = $4 AND etat = 'attente'").bind(&q.nature).bind(&q.ids).bind(id).bind(c.saison_id).execute(&mut *tx).await?.rows_affected();
    if n == 0 {
        return Err(Erreur::Introuvable);
    }
    recu(&mut tx, u.id, id, adhesion, &q.nature, &c.saison).await?;
    tx.commit().await?;
    Ok(aller(&format!("/adherents/{id}?onglet=dossier&m=document")))
}
async fn recu(c: &mut PgConnection, auteur: i64, personne: i64, adhesion: i64, nature: &str, saison: &str) -> sqlx::Result<()> {
    let avant: Option<String> = sqlx::query_scalar("SELECT doc_type FROM adhesion WHERE id = $1 FOR UPDATE").bind(adhesion).fetch_one(&mut *c).await?;
    sqlx::query("UPDATE adhesion SET doc_type = $1, doc_le = $2 WHERE id = $3").bind(nature).bind(auj()).bind(adhesion).execute(&mut *c).await?;
    journal::ecrire(c, Some(auteur), "validation", "documents", Some(personne), json!({"avant": avant, "apres": nature, "saison": saison})).await
}
pub async fn refuser(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>, Form(q): Form<Decision>) -> Resultat {
    let mut tx = st.db.begin().await?;
    let n = sqlx::query("DELETE FROM document WHERE id = ANY($1) AND personne_id = $2 AND etat = 'attente'").bind(&q.ids).bind(id).execute(&mut *tx).await?.rows_affected();
    if n == 0 {
        return Err(Erreur::Introuvable);
    }
    journal::ecrire(&mut tx, Some(u.id), "refus", "documents", Some(id), json!({"texte": "fichier refusé et effacé"})).await?;
    tx.commit().await?;
    Ok(aller(&format!("/adherents/{id}?onglet=dossier&m=doc_refuse")))
}
pub async fn supprimer(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>) -> Resultat {
    let mut tx = st.db.begin().await?;
    let p: Option<Option<i64>> = sqlx::query_scalar("DELETE FROM document WHERE id = $1 AND demande_id IS NULL RETURNING personne_id").bind(id).fetch_optional(&mut *tx).await?;
    let p = p.ok_or(Erreur::Introuvable)?;
    journal::ecrire(&mut tx, Some(u.id), "suppression", "documents", p, json!({"fichier": id})).await?;
    tx.commit().await?;
    let Some(p) = p else { return Ok(aller("/validations/documents?m=doc_efface")) };
    Ok(aller(&format!("/adherents/{p}?onglet=dossier&m=doc_efface")))
}
fn vue_ajout(a: &Adherent, e: Option<&str>) -> Markup {
    feuille("Ajouter un document", None, e, html! {
        p.msg { (a.prenom) " " (a.nom) }
        (champs(a.doc_type.as_deref().unwrap_or("Certificat")))
        p.foot { "Le document sera marqué reçu et gardé dans la fiche." }
        button.p.esp type="button" hx-post={"/adherents/" (a.id) "/document"} hx-encoding="multipart/form-data" hx-target="#dlg" hx-disabled-elt="this" { "Enregistrer" }
    })
}
pub async fn ajout(State(st): State<Etat>, Path(id): Path<i64>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let a = un(&st.db, &c, id).await?;
    a.adhesion_id.ok_or(Erreur::Introuvable)?;
    Ok(vue_ajout(&a, None).into_response())
}
pub async fn ajouter(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>, m: Result<Multipart, axum::extract::multipart::MultipartRejection>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let a = un(&st.db, &c, id).await?;
    let adhesion = a.adhesion_id.ok_or(Erreur::Introuvable)?;
    let Ok(m) = m else { return Err(Erreur::Introuvable) };
    let x = match lire(m).await.1 {
        Ok(x) => x,
        Err(e) => return Ok(a_corriger(vue_ajout(&a, Some(&e)))),
    };
    let mut tx = st.db.begin().await?;
    sqlx::query("INSERT INTO document (saison_id, personne_id, nature, etat, mime, contenu, depose_par) VALUES ($1,$2,$3,'accepte',$4,$5,$6)").bind(c.saison_id).bind(id).bind(&x.nature).bind(x.mime).bind(&x.contenu).bind(u.id).execute(&mut *tx).await?;
    journal::ecrire(&mut tx, Some(u.id), "document_depose", "documents", Some(id), json!({"texte": "par le bureau"})).await?;
    recu(&mut tx, u.id, id, adhesion, &x.nature, &c.saison).await?;
    tx.commit().await?;
    Ok(aller(&format!("/adherents/{id}?onglet=dossier&m=document")))
}
/// Lien à copier dans un SMS ou un message.
pub async fn lien(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>, h: HeaderMap) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let a = un(&st.db, &c, id).await?;
    let mut tx = st.db.begin().await?;
    let j = creer_lien(&mut tx, Cible::Famille(a.famille_id)).await?;
    journal::ecrire(&mut tx, Some(u.id), "lien_depot", "documents", Some(id), json!({})).await?;
    tx.commit().await?;
    Ok(feuille("Lien de dépôt", None, None, html! {
        p.msg { "À envoyer à la famille de " (a.prenom) " " (a.nom) ". Elle pourra déposer une photo ou un PDF, sans compte." }
        div.g { label.f { input #lien readonly value=(adresse(&st, &h, &format!("/depot/{j}"))) aria-label="Lien de dépôt"; button.t type="button" data-copier="#lien" { "Copier" } } }
        p.foot { "Valable 60 jours, pour toute la famille. Il ne permet pas de relire les documents déposés." }
    }).into_response())
}
/// Partie « Documents » de la fiche.
pub fn dans_la_fiche(a: &Adherent, l: &[Document], u: &Utilisateur) -> Markup {
    let (lire, modif) = (u.peut(Action::VoirSante), u.peut(Action::ModifierAdherents));
    html! {
        h2 { "Certificats et attestations" }
        div.g {
            @for d in l { @let t = html! { div { (d.nature) " " (d.saison) br; small { "Déposé le " (d.quand()) " par " (d.par.as_deref().unwrap_or("la famille")) } } };
                @if lire { button.r hx-get={"/documents/" (d.id) "/voir"} hx-target="#dlg" { (t) (ic("suite")) } } @else { div.r { (t) } }
            }
            @if l.is_empty() { p.empty { "Aucun document conservé" } }
            @if modif && a.adhesion_id.is_some() {
                button.r.t hx-get={"/adherents/" (a.id) "/document"} hx-target="#dlg" { "Ajouter une photo ou un PDF" }
                button.r.t hx-post={"/adherents/" (a.id) "/lien"} hx-target="#dlg" { "Lien de dépôt pour la famille" }
            }
        }
        @if !lire && !l.is_empty() { p.foot { "Ces documents sont lisibles par les personnes autorisées à voir la santé." } }
    }
}
pub async fn voir(State(st): State<Etat>, Path(id): Path<i64>) -> Resultat {
    let d: Document = sqlx::query_as(&format!("{DOCUMENT} WHERE d.id = $1 AND d.personne_id IS NOT NULL")).bind(id).fetch_optional(&st.db).await?.ok_or(Erreur::Introuvable)?;
    Ok(feuille(&format!("{} {}", d.nature, d.saison), None, None, html! {
        p.msg { "Déposé le " (d.quand()) " par " (d.par.as_deref().unwrap_or("la famille")) @if d.etat == "attente" { ", à vérifier" } }
        (d.vue())
        button.t.ko.esp type="button" hx-post={"/documents/" (d.id) "/supprimer"} hx-target="#dlg" hx-confirm="Effacer définitivement ce fichier ? La validation du dossier ne change pas." { "Effacer le fichier" }
    }).into_response())
}

// ---- Page publique : déposer sans lien personnel ----
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Declare {
    pub prenom: String,
    pub nom: String,
    pub naissance: String,
    pub contact: String,
    /// Champ caché : seul un robot le remplit.
    #[serde(skip)]
    piege: String,
}
impl Declare {
    fn qui(&self) -> String {
        format!("{} {}", self.prenom, self.nom)
    }
}
/// Fichiers non rattachés gardés au plus : une page publique ne doit pas pouvoir remplir le disque.
const NON_RATTACHES_MAX: i64 = 200;
fn vue_certificat(d: &Declare, fait: Option<&str>, e: Option<&str>) -> Markup {
    let q = |nom: &str, titre: &str, v: &str, genre: &str| html! { label.f { span { (titre) } input name=(nom) type=(genre) value=(v) required maxlength="200" autocomplete="off"; } };
    html! { div #depots {
        @if let Some(p) = fait {
            p.msg.ok role="status" { b { "Document déposé pour " (p) "." } " Le bureau va le vérifier." }
            a.p.esp.bt href="/certificat" { "Déposer pour une autre personne" }
        } @else {
            @if let Some(e) = e { p.msg.ko role="alert" { (e) } }
            form hx-post="/certificat" hx-encoding="multipart/form-data" hx-target="#depots" hx-swap="outerHTML show:window:top" hx-disabled-elt="find button.p" {
                h2 { "Pour qui est ce document ? (le pratiquant)" }
                div.g { (q("prenom", "Prénom", &d.prenom, "text")) (q("nom", "Nom", &d.nom, "text")) (q("naissance", "Naissance", &d.naissance, "date")) }
                h2 { "Pour vous joindre" }
                div.g { (q("contact", "Tél. ou e-mail", &d.contact, "text")) }
                div.cache aria-hidden="true" { input name="site" tabindex="-1" autocomplete="off"; }
                h2 { "Le document" }
                (champs("Certificat"))
                button.p.esp { "Déposer" }
            }
        }
        a.t.esp href="/inscription/quitter?fini=1" { (if fait.is_some() { "Terminer" } else { "Quitter" }) }
    } }
}
pub async fn page_certificat(State(st): State<Etat>) -> Resultat {
    let nom: Option<String> = sqlx::query_scalar("SELECT nom FROM reglages").fetch_optional(&st.db).await?;
    let nom = nom.ok_or(Erreur::Introuvable)?;
    let o = super::inscriptions::options(&st).await?;
    Ok(page_simple("Déposer un certificat", html! {
        p.sub { (nom) }
        @if !st.cookie_sur { p.msg.ko { "Ceci est un essai. Ne déposez pas de vrai document." } }
        @if o.depot {
            p { "Certificat médical ou attestation de santé, en photo ou en PDF. Un document par personne." }
            (vue_certificat(&Declare::default(), None, None))
            (mentions(o.conservation))
        } @else { p.msg { "Le dépôt en ligne n'est pas ouvert. Contactez l'association." } }
    }).into_response())
}
pub async fn deposer_certificat(State(st): State<Etat>, m: Result<Multipart, axum::extract::multipart::MultipartRejection>) -> Resultat {
    if !super::inscriptions::options(&st).await?.depot {
        return Err(Erreur::Introuvable);
    }
    let Ok(m) = m else { return Err(Erreur::Introuvable) };
    // Avant de lire le fichier : la page est ouverte à tous.
    let libre: i64 = sqlx::query_scalar("SELECT count(*) FROM document WHERE declare IS NOT NULL").fetch_one(&st.db).await?;
    if libre >= NON_RATTACHES_MAX || !noter_essai(&st.db, "certificat", 60).await? {
        return Ok(a_corriger(vue_certificat(&Declare::default(), None, Some("Trop d'envois pour le moment. Réessayez dans 15 minutes, ou contactez l'association."))));
    }
    let mut d = Declare::default();
    let envoi = lire_dans(m, &mut -1, &mut d).await;
    let refuser = |e: &str| Ok(a_corriger(vue_certificat(&d, None, Some(e))));
    if d.prenom.is_empty() || d.nom.is_empty() || d.contact.is_empty() {
        return refuser("Indiquez le prénom et le nom du pratiquant, et comment vous joindre.");
    }
    let Some(ne) = d.naissance.parse::<NaiveDate>().ok().filter(|n| *n <= auj() && age(auj(), *n) <= 120) else { return refuser("La date de naissance n'est pas valable.") };
    let x = match envoi {
        Ok(x) => x,
        Err(e) => return refuser(&e),
    };
    let qui = d.qui();
    if !d.piege.is_empty() {
        return Ok(vue_certificat(&d, Some(&qui), None).into_response());
    }
    if !noter_essai(&st.db, &format!("certificat:{}:{ne}", normaliser(&qui)), 8).await? {
        return refuser("Trop de documents pour cette personne. Réessayez dans 15 minutes.");
    }
    let c = Contexte::charger(&st.db).await?;
    // Même réponse, que la personne soit connue ou non : la page ne renseigne pas un curieux.
    let mut l: Vec<Adherent> = sqlx::query_as(&format!("{ADHERENT} WHERE p.naissance = $2 AND a.id IS NOT NULL AND a.doc_type IS NULL AND (SELECT count(*) FROM document d WHERE d.personne_id = p.id AND d.etat = 'attente') < $3")).bind(c.saison_id).bind(ne).bind(FICHIERS_MAX).fetch_all(&st.db).await?;
    l.retain(|a| normaliser(&format!("{} {}", a.prenom, a.nom)) == normaliser(&qui));
    let trouve = if let [a] = &l[..] { Some(a.id) } else { None };
    let mut tx = st.db.begin().await?;
    sqlx::query("INSERT INTO document (saison_id, personne_id, declare, nature, mime, contenu) VALUES ($1,$2,$3,$4,$5,$6)")
        .bind(c.saison_id).bind(trouve).bind(trouve.is_none().then_some(Json(&d))).bind(&x.nature).bind(x.mime).bind(&x.contenu).execute(&mut *tx).await?;
    if let Some(p) = trouve {
        journal::ecrire(&mut tx, None, "document_depose", "documents", Some(p), json!({"texte": format!("par la page publique, contact : {}", d.contact)})).await?;
    }
    tx.commit().await?;
    Ok(vue_certificat(&d, Some(&qui), None).into_response())
}
pub async fn a_rattacher(st: &Etat) -> sqlx::Result<Vec<(i64, Declare)>> {
    let l: Vec<(i64, Json<Declare>)> = sqlx::query_as("SELECT id, declare FROM document WHERE declare IS NOT NULL ORDER BY id").fetch_all(&st.db).await?;
    Ok(l.into_iter().map(|(i, d)| (i, d.0)).collect())
}
/// Section de la page « Certificats ».
pub fn vue_a_rattacher(l: &[(i64, Declare)]) -> Markup {
    html! { @if !l.is_empty() {
        h2 { "Déposés, à rattacher à une fiche" }
        div.g { @for (i, d) in l { button.r hx-get={"/documents/" (i) "/rattacher"} hx-target="#dlg" { div { strong { (d.qui()) } small { "Personne non reconnue automatiquement" } } (ic("suite")) } } }
    } }
}
async fn vue_rattacher(st: &Etat, id: i64, e: Option<&str>) -> Resultat<Markup> {
    let c = Contexte::charger(&st.db).await?;
    let doc: Document = sqlx::query_as(&format!("{DOCUMENT} WHERE d.id = $1 AND d.declare IS NOT NULL")).bind(id).fetch_optional(&st.db).await?.ok_or(Erreur::Introuvable)?;
    let d = a_rattacher(st).await?.into_iter().find(|x| x.0 == id).ok_or(Erreur::Introuvable)?.1;
    let ne = d.naissance.parse::<NaiveDate>().ok();
    let mut l = super::adherents::inscrits(&st.db, &c).await?;
    // Les plus ressemblants d'abord : même date de naissance, puis même nom ou prénom.
    let score = |a: &Adherent| (Some(a.naissance) == ne) as i32 * 2 + (normaliser(&a.nom) == normaliser(&d.nom)) as i32 * 2 + (normaliser(&a.prenom) == normaliser(&d.prenom)) as i32;
    l.sort_by_key(|a| (-score(a), a.cle()));
    let proche = l.first().is_some_and(|a| score(a) >= 3);
    Ok(feuille("Document à rattacher", Some(&format!("/documents/{id}/rattacher")), e, html! {
        div.g {
            @for (t, v) in [("Déposé pour", d.qui()), ("Naissance", ne.map(crate::vues::date).unwrap_or_default()), ("Contact", d.contact.clone())] { div.f { span { (t) } span.v { (v) } } }
        }
        (doc.vue())
        h2 { "À quelle fiche ?" }
        div.g { label.f { select name="personne" required aria-label="Adhérent" {
            option value="" { "Choisir" }
            @for (i, a) in l.iter().enumerate() { option value=(a.id) selected[i == 0 && proche] { (a.nom) " " (a.prenom) ", " (crate::vues::date(a.naissance)) } }
        } } }
        p.foot { "Si la personne n'est pas dans la liste, inscrivez-la d'abord : le document attendra ici." }
        button.p.esp { "Rattacher" }
        button.t.ko type="button" hx-post={"/documents/" (id) "/supprimer"} hx-target="#dlg" hx-confirm={"Refuser et effacer le document déposé pour " (d.qui()) " ?"} { "Refuser et effacer" }
    }))
}
pub async fn rattacher(State(st): State<Etat>, Path(id): Path<i64>) -> Resultat {
    Ok(vue_rattacher(&st, id, None).await?.into_response())
}
#[derive(Deserialize)]
pub struct Choix {
    #[serde(default)]
    personne: String,
}
pub async fn enregistrer_rattachement(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>, Form(q): Form<Choix>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let a = match q.personne.parse() {
        Ok(p) => un(&st.db, &c, p).await?,
        Err(_) => return Ok(a_corriger(vue_rattacher(&st, id, Some("Choisissez la fiche.")).await?)),
    };
    a.adhesion_id.ok_or(Erreur::Introuvable)?;
    let mut tx = st.db.begin().await?;
    // Dossier déjà en règle : le fichier est seulement conservé. Sinon il reste à vérifier.
    let n = sqlx::query("UPDATE document SET personne_id = $1, declare = NULL, etat = CASE WHEN $2 THEN 'accepte' ELSE 'attente' END WHERE id = $3 AND declare IS NOT NULL").bind(a.id).bind(a.doc_type.is_some()).bind(id).execute(&mut *tx).await?.rows_affected();
    if n == 0 {
        return Err(Erreur::Introuvable);
    }
    journal::ecrire(&mut tx, Some(u.id), "document_depose", "documents", Some(a.id), json!({"texte": "rattaché par le bureau"})).await?;
    tx.commit().await?;
    Ok(aller(&format!("/adherents/{}?onglet=dossier&m=doc_rattache", a.id)))
}

/// Efface les fichiers plus vieux que la durée choisie. Appelé au démarrage, puis chaque jour.
pub async fn purger(st: &Etat) -> anyhow::Result<u64> {
    let ans = super::inscriptions::options(st).await?.conservation.max(1);
    let mut tx = st.db.begin().await?;
    let n = sqlx::query("DELETE FROM document WHERE depose_le < now() - make_interval(years => $1)").bind(ans).execute(&mut *tx).await?.rows_affected();
    if n > 0 {
        journal::ecrire(&mut tx, None, "suppression", "documents", None, json!({"texte": format!("{n} fichier(s) de plus de {ans} an(s), effacement automatique")})).await?;
    }
    tx.commit().await?;
    Ok(n)
}

// ---- Suite d'une demande d'inscription ----
/// La demande est acceptée : ses fichiers et ses liens rejoignent la famille. `places` : la personne créée ou reprise, par rang.
pub async fn ranger(c: &mut PgConnection, demande: i64, famille: i64, places: &[(i32, i64)]) -> sqlx::Result<()> {
    for (rang, personne) in places {
        sqlx::query("UPDATE document SET personne_id = $1, demande_id = NULL, rang = NULL WHERE demande_id = $2 AND rang = $3").bind(personne).bind(demande).bind(rang).execute(&mut *c).await?;
    }
    sqlx::query("DELETE FROM document WHERE demande_id = $1").bind(demande).execute(&mut *c).await?;
    sqlx::query("UPDATE lien_depot SET famille_id = $1, demande_id = NULL WHERE demande_id = $2").bind(famille).bind(demande).execute(c).await?;
    Ok(())
}
pub async fn effacer(c: &mut PgConnection, demande: i64) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM document WHERE demande_id = $1").bind(demande).execute(&mut *c).await?;
    sqlx::query("DELETE FROM lien_depot WHERE demande_id = $1").bind(demande).execute(c).await?;
    Ok(())
}

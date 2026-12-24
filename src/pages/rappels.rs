//! Rappels par e-mail, et suivi de tous les e-mails envoyés.
use axum::extract::{Extension, Path, State};
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use axum_extra::extract::{Form, Query};
use chrono::{DateTime, Local, Utc};
use maud::{Markup, html};
use serde::Deserialize;
use serde_json::json;

use super::adherents::{Adherent, Contexte, inscrits};
use super::documents;
use crate::auth::jeton;
use crate::courrier::{Courrier, vider};
use crate::droits::Utilisateur;
use crate::erreurs::{Erreur, Resultat};
use crate::metier::{euros, normaliser};
use crate::vues::{Cadre, a_corriger, aller, champ, feuille, ic};
use crate::{Etat, journal};

const GENRES: [(&str, &str); 3] = [("paiement", "Paiement"), ("certificat", "Certificat"), ("deux", "Les deux")];
fn genre(g: &str) -> &'static str {
    GENRES.iter().find(|x| x.0 == g).map_or("paiement", |x| x.0)
}

struct Besoin<'a> {
    famille: i64,
    email: &'a str,
    nom: String,
    /// Prénom, reste à régler, document manquant : seulement ce que ce type de rappel réclame.
    membres: Vec<(&'a str, i64, bool)>,
}
impl Besoin<'_> {
    fn reste(&self) -> i64 {
        self.membres.iter().map(|m| m.1).sum()
    }
    fn detail(&self) -> String {
        let mut l: Vec<String> = self.membres.iter().filter(|m| m.1 > 0).map(|m| format!("- {} : {} à régler", m.0, euros(m.1))).collect();
        if l.len() > 1 {
            l.push(format!("  soit {} au total", euros(self.reste())));
        }
        l.extend(self.membres.iter().filter(|m| m.2).map(|m| format!("- {} : certificat médical ou attestation à fournir", m.0)));
        l.join("\n")
    }
    fn resume(&self) -> String {
        let noms = |f: &dyn Fn(&(&str, i64, bool)) -> bool| self.membres.iter().filter(|m| f(m)).map(|m| m.0).collect::<Vec<_>>().join(", ");
        let (p, d) = (noms(&|m| m.1 > 0), noms(&|m| m.2));
        [(!p.is_empty()).then(|| format!("{} ({p})", euros(self.reste()))), (!d.is_empty()).then(|| format!("certificat ({d})"))].into_iter().flatten().collect::<Vec<_>>().join(", ")
    }
}
fn besoins<'a>(l: &'a [Adherent], g: &str) -> Vec<Besoin<'a>> {
    let mut v: Vec<Besoin> = vec![];
    for a in l {
        let reste = if g == "certificat" { 0 } else { a.reste().max(0) };
        let doc = g != "paiement" && a.doc_type.is_none() && !a.depose;
        if reste == 0 && !doc {
            continue;
        }
        let m = (a.prenom.as_str(), reste, doc);
        match v.iter_mut().find(|b| b.famille == a.famille_id) {
            Some(b) => b.membres.push(m),
            None => v.push(Besoin { famille: a.famille_id, email: &a.email, nom: if a.responsable.is_empty() { format!("{} {}", a.prenom, a.nom) } else { a.responsable.clone() }, membres: vec![m] }),
        }
    }
    v
}
async fn tries(st: &Etat, c: &Contexte) -> sqlx::Result<Vec<Adherent>> {
    let mut l = inscrits(&st.db, c).await?;
    l.sort_by_key(|a| a.cle());
    Ok(l)
}
pub fn avis(st: &Etat) -> Markup {
    html! { @match &*st.courrier {
        Courrier::Essai(_) => p.msg.att { "Essai : les e-mails sont préparés et affichés, mais aucun ne part." },
        Courrier::Absent => p.msg.att { "L'envoi d'e-mails n'est pas encore configuré sur le serveur. La marche à suivre est dans la notice (README)." },
        _ => {}
    } }
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Demande {
    genre: String,
    m: Option<String>,
}
pub async fn liste(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Query(d): Query<Demande>) -> Resultat {
    let g = genre(&d.genre);
    let c = Contexte::charger(&st.db).await?;
    let l = tries(&st, &c).await?;
    let b = besoins(&l, g);
    let derniers: Vec<(i64, DateTime<Utc>, bool)> = sqlx::query_as("SELECT famille_id, max(cree_le), max(cree_le) > now() - interval '7 days' FROM courriel WHERE genre <> 'facture' AND etat <> 'echec' GROUP BY 1").fetch_all(&st.db).await?;
    let cadre = Cadre::charger(&st, &u, "rappels", d.m).await?;
    Ok(cadre.page("Rappels", html! {
        h1 { "Rappels" }
        (avis(&st))
        div.seg role="group" aria-label="Type de rappel" { @for (k, t) in GENRES { a href={"/rappels?genre=" (k)} aria-current=[(k == g).then_some("true")] { (t) } } }
        label.s { (ic("chercher")) input type="search" data-chercher="#gens" placeholder="Nom ou prénom" aria-label="Rechercher" autocomplete="off"; }
        form #lot data-mot="famille" hx-get="/rappels/message" hx-target="#dlg" {
            input type="hidden" name="genre" value=(g);
            div.cnt.esp { span { (b.len()) " famille" @if b.len() > 1 { "s" } b #coches {} } @if !b.is_empty() { button.t type="button" data-tout="#gens" { "Tout cocher" } } }
            div.g #gens {
                @for b in &b {
                    @let dernier = derniers.iter().find(|x| x.0 == b.famille);
                    label.r data-texte=(normaliser(&format!("{} {}", b.nom, b.membres.iter().map(|m| m.0).collect::<Vec<_>>().join(" ")))) {
                        input type="checkbox" name="ids" value=(b.famille) checked[!dernier.is_some_and(|x| x.2)];
                        div { strong { (b.nom) } small { (b.resume()) @if let Some(x) = dernier { br; "Rappel du " (x.1.with_timezone(&Local).format("%d/%m/%Y")) } } }
                    }
                }
                p.empty hidden[!b.is_empty()] { "Personne à relancer" }
            }
            @if !b.is_empty() { div.stk { button.p #go disabled { "Cochez au moins une famille" } } }
        }
        p.foot { "Les familles déjà relancées depuis moins de 7 jours ne sont pas cochées d'avance." }
        a.t.esp href="/courriels" { "Voir les e-mails envoyés" (ic("suite")) }
    }).into_response())
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Saisie {
    envoi: String,
    genre: String,
    ids: Vec<i64>,
    objet: String,
    corps: String,
}
fn modele(g: &str) -> (String, String) {
    let (objet, phrase) = match g {
        "certificat" => ("Document médical à fournir", "Il nous manque encore un document pour compléter votre dossier :"),
        "deux" => ("Dossier à compléter", "Votre dossier est presque complet. Il reste :"),
        _ => ("Cotisation à régler", "Sauf erreur de notre part, il reste un montant à régler :"),
    };
    let depot = if g == "paiement" { "" } else { "Vous pouvez déposer le document en ligne, avec une photo ou un PDF :\n[lien]\n\n" };
    (format!("{objet}, saison [saison]"), format!("Bonjour [responsable],\n\n{phrase}\n\n[détail]\n\n{depot}Si c'est déjà fait, ne tenez pas compte de ce message. Pour toute question, répondez simplement à cet e-mail.\n\nMerci,\n[association]"))
}
/// Montré dans l'aperçu : le vrai lien n'est créé qu'à l'envoi.
const LIEN: &str = "(lien personnel de la famille)";
fn remplir(t: &str, b: &Besoin, saison: &str, association: &str, lien: &str) -> String {
    // En un seul passage : un nom contenant « [détail] » ne déclenche pas un second remplacement.
    let vars = [("[responsable]", b.nom.clone()), ("[détail]", b.detail()), ("[saison]", saison.into()), ("[association]", association.into()), ("[lien]", lien.into())];
    let (mut r, mut reste) = (String::new(), t);
    while let Some(i) = reste.find('[') {
        r.push_str(&reste[..i]);
        reste = &reste[i..];
        match vars.iter().find(|v| reste.starts_with(v.0)) {
            Some((k, v)) => {
                r.push_str(v);
                reste = &reste[k.len()..];
            }
            None => {
                r.push('[');
                reste = &reste[1..];
            }
        }
    }
    r + reste
}
fn apercu_de(s: &Saisie, b: &[&Besoin], c: &Contexte, association: &str) -> Markup {
    html! { @if let Some(b) = b.first() {
        h2 { "Aperçu pour " (b.nom) }
        div.pap { small { "À : " (b.email) } p { b { (remplir(&s.objet, b, &c.saison, association, LIEN)) } } p.texte { (remplir(&s.corps, b, &c.saison, association, LIEN)) } }
    } }
}
fn vue(st: &Etat, s: &Saisie, b: &[&Besoin], c: &Contexte, association: &str, e: Option<&str>) -> Markup {
    let n = b.len();
    let pl = if n > 1 { "s" } else { "" };
    feuille("Rappel", Some("/rappels"), e, html! {
        input type="hidden" name="envoi" value=(s.envoi);
        @for i in &s.ids { input type="hidden" name="ids" value=(i); }
        fieldset.seg { legend.cache { "Quel rappel ?" } @for (k, t) in GENRES { label { input type="radio" name="genre" id={"g-" (k)} value=(k) checked[s.genre == k] hx-get="/rappels/message" hx-include="#fm [name=ids], #fm [name=genre]:checked" hx-params="ids,genre" hx-trigger="change" hx-target="#dlg"; span { (t) } } } }
        (avis(st))
        @if n == 0 { p.msg { "Rien à réclamer pour ce type de rappel." } } @else {
            p.msg { b { (n) } " e-mail" (pl) ", un par famille." }
            div hx-post="/rappels/apercu" hx-trigger="change" hx-include="#fm" hx-target="#apercu" {
                div.g { (champ("objet", "Objet", &s.objet, "text", true)) }
                h2 { "Message" }
                textarea.haut name="corps" id="c-corps" maxlength="5000" required aria-label="Message" { (s.corps) }
            }
            p.foot { "[responsable], [détail], [saison], [association] et [lien] sont remplacés pour chaque famille. [lien] est la page de dépôt du certificat, valable 60 jours." }
            div #apercu { (apercu_de(s, b, c, association)) }
            button.p.esp disabled[!st.courrier.pret()] { "Envoyer " (n) " e-mail" (pl) }
        }
    })
}
async fn association(st: &Etat) -> sqlx::Result<String> {
    sqlx::query_scalar("SELECT nom FROM reglages").fetch_one(&st.db).await
}
pub async fn message(State(st): State<Etat>, Query(mut s): Query<Saisie>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let l = tries(&st, &c).await?;
    s.genre = genre(&s.genre).into();
    s.envoi = jeton()[..32].into();
    (s.objet, s.corps) = modele(&s.genre);
    let b = besoins(&l, &s.genre);
    let b: Vec<&Besoin> = b.iter().filter(|b| s.ids.contains(&b.famille)).collect();
    Ok(vue(&st, &s, &b, &c, &association(&st).await?, None).into_response())
}
pub async fn apercu(State(st): State<Etat>, Form(s): Form<Saisie>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let l = tries(&st, &c).await?;
    let b = besoins(&l, genre(&s.genre));
    let b: Vec<&Besoin> = b.iter().filter(|b| s.ids.contains(&b.famille)).collect();
    Ok(apercu_de(&s, &b, &c, &association(&st).await?).into_response())
}
pub fn texte(s: &str, max: usize) -> String {
    s.trim().replace("\r\n", "\n").chars().filter(|c| !c.is_control() || *c == '\n').take(max).collect()
}
pub async fn envoyer(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, h: HeaderMap, Form(mut s): Form<Saisie>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let l = tries(&st, &c).await?;
    s.genre = genre(&s.genre).into();
    s.objet = texte(&s.objet, 200).replace('\n', " ");
    s.corps = texte(&s.corps, 5000);
    let b = besoins(&l, &s.genre);
    let b: Vec<&Besoin> = b.iter().filter(|b| s.ids.contains(&b.famille)).collect();
    let nom = association(&st).await?;
    let refuser = |e: &str| Ok(a_corriger(vue(&st, &s, &b, &c, &nom, Some(e))));
    if !st.courrier.pret() {
        return refuser("L'envoi d'e-mails n'est pas configuré.");
    }
    if b.is_empty() || s.envoi.len() != 32 {
        return refuser("Il n'y a plus rien à envoyer. Fermez cette fenêtre et recommencez.");
    }
    if s.objet.is_empty() || s.corps.is_empty() {
        return refuser("Indiquez un objet et un message.");
    }
    let mut tx = st.db.begin().await?;
    let mut n = 0;
    for (rang, x) in b.iter().enumerate() {
        let objet = remplir(&s.objet, x, &c.saison, &nom, "");
        let lien = if s.corps.contains("[lien]") { documents::adresse(&st, &h, &format!("/depot/{}", documents::creer_lien(&mut tx, documents::Cible::Famille(x.famille)).await?)) } else { String::new() };
        // Un même envoi répété ne crée rien de plus.
        n += sqlx::query("INSERT INTO courriel (famille_id, genre, destinataire, objet, corps, auteur_id, envoi, rang) VALUES ($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT DO NOTHING")
            .bind(x.famille).bind(&s.genre).bind(x.email).bind(objet).bind(remplir(&s.corps, x, &c.saison, &nom, &lien)).bind(u.id).bind(&s.envoi).bind(rang as i32).execute(&mut *tx).await?.rows_affected();
    }
    if n > 0 {
        journal::ecrire(&mut tx, Some(u.id), "rappel", "courriel", None, json!({"texte": format!("{} : {n} famille{}", GENRES.iter().find(|g| g.0 == s.genre).map_or("", |g| g.1), if n > 1 { "s" } else { "" }), "familles": b.iter().map(|x| x.famille).collect::<Vec<_>>()})).await?;
    }
    tx.commit().await?;
    tokio::spawn(vider(st.clone()));
    Ok(aller("/courriels?m=courriels"))
}

#[derive(sqlx::FromRow)]
struct Courriel {
    id: i64,
    genre: String,
    destinataire: String,
    objet: String,
    corps: String,
    etat: String,
    erreur: String,
    auteur: String,
    cree_le: DateTime<Utc>,
    facture_id: Option<i64>,
}
const COURRIEL: &str = "SELECT c.id, c.genre, c.destinataire, c.objet, c.corps, c.etat, c.erreur, u.nom AS auteur, c.cree_le, c.facture_id FROM courriel c JOIN utilisateur u ON u.id = c.auteur_id";
impl Courriel {
    fn etat(&self) -> Markup {
        html! { @match self.etat.as_str() {
            "envoye" => span.ok { "Envoyé" },
            "essai" => span.sub { "Essai, pas envoyé" },
            "echec" => span.ko { "En erreur" },
            _ => span.att { "En cours" },
        } }
    }
    fn quand(&self) -> String {
        self.cree_le.with_timezone(&Local).format("%d/%m/%Y à %H:%M").to_string()
    }
}
pub async fn courriels(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Query(d): Query<Demande>) -> Resultat {
    let l: Vec<Courriel> = sqlx::query_as(&format!("{COURRIEL} ORDER BY c.id DESC LIMIT 200")).fetch_all(&st.db).await?;
    let attente = l.iter().filter(|c| matches!(c.etat.as_str(), "a_envoyer" | "en_cours")).count();
    let echecs = l.iter().filter(|c| c.etat == "echec").count();
    let cadre = Cadre::charger(&st, &u, "rappels", d.m).await?;
    Ok(cadre.page("E-mails envoyés", html! {
        (crate::vues::retour("/rappels", "Rappels"))
        h1 { "E-mails envoyés" }
        (avis(&st))
        div #liste {
            div.cnt.esp hx-get=[(attente > 0).then_some("/courriels")] hx-trigger="load delay:2s" hx-select="#liste" hx-target="#liste" hx-swap="outerHTML" {
                span { @if attente > 0 { (attente) " en cours d'envoi" } @else { (l.len()) " e-mail" @if l.len() > 1 { "s" } } @if echecs > 0 { b.ko { ", " (echecs) " en erreur" } } }
            }
            div.g {
                @for c in &l { button.r hx-get={"/courriels/" (c.id)} hx-target="#dlg" { div { strong { (c.destinataire) } small { (c.objet) br; (c.quand()) } } small { (c.etat()) } (ic("suite")) } }
                @if l.is_empty() { p.empty { "Aucun e-mail pour l'instant" } }
            }
        }
    }).into_response())
}
fn vue_courriel(st: &Etat, c: &Courriel) -> Markup {
    feuille("E-mail", None, None, html! {
        p.msg { (c.etat()) ", par " (c.auteur) " le " (c.quand()) }
        @if !c.erreur.is_empty() { p.msg.ko { (c.erreur) } }
        div.pap { small { "À : " (c.destinataire) } p { b { (c.objet) } } p.texte { (c.corps) } @if c.genre == "facture" { p { small { "Pièce jointe : la facture en PDF" } } } }
        @if let Some(f) = c.facture_id { a.t.esp href={"/factures/" (f)} { "Voir la facture" (ic("suite")) } }
        @if c.etat == "echec" && st.courrier.pret() { button.p.esp type="button" hx-post={"/courriels/" (c.id) "/renvoyer"} hx-target="#dlg" { "Renvoyer" } }
    })
}
pub async fn courriel(State(st): State<Etat>, Path(id): Path<i64>) -> Resultat {
    let c: Courriel = sqlx::query_as(&format!("{COURRIEL} WHERE c.id = $1")).bind(id).fetch_optional(&st.db).await?.ok_or(Erreur::Introuvable)?;
    Ok(vue_courriel(&st, &c).into_response())
}
pub async fn renvoyer(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>) -> Resultat {
    let mut tx = st.db.begin().await?;
    let a: Option<String> = sqlx::query_scalar("UPDATE courriel SET etat = 'a_envoyer', erreur = '' WHERE id = $1 AND etat = 'echec' RETURNING destinataire").bind(id).fetch_optional(&mut *tx).await?;
    let a = a.ok_or(Erreur::Introuvable)?;
    journal::ecrire(&mut tx, Some(u.id), "renvoi", "courriel", Some(id), json!({"texte": a})).await?;
    tx.commit().await?;
    tokio::spawn(vider(st.clone()));
    Ok(aller("/courriels?m=courriels"))
}

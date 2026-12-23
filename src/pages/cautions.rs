//! Cautions : gardées, encaissées, rendues ou remboursées. Jamais comptées dans la cotisation.
use axum::extract::{Extension, Path, State};
use axum::response::IntoResponse;
use axum_extra::extract::Form;
use chrono::{Datelike, Months, NaiveDate};
use maud::{Markup, html};
use serde::Deserialize;
use serde_json::json;

use super::adherents::{Adherent, Contexte, auj, un};
use super::rappels::texte;
use crate::auth::jeton;
use crate::droits::{Action, Utilisateur};
use crate::erreurs::{Erreur, Resultat};
use crate::metier::{centimes, euros, mois};
use crate::vues::{a_corriger, aller, champ, choix, date, feuille, ic};
use crate::{Etat, journal};

#[derive(sqlx::FromRow)]
pub struct Caution {
    pub id: i64,
    pub personne_id: i64,
    pub nom: String,
    pub mode: String,
    pub centimes: i64,
    pub numero: String,
    pub le: NaiveDate,
    pub mois: Option<NaiveDate>,
    pub etat: String,
    pub rembourse: i64,
    pub motif: String,
    pub auteur: String,
}
const CAUTION: &str = "SELECT c.id, a.personne_id, p.prenom || ' ' || p.nom AS nom, c.mode, c.centimes, c.numero, c.le, c.mois, c.etat, c.rembourse, c.motif, u.nom AS auteur
  FROM caution c JOIN adhesion a ON a.id = c.adhesion_id JOIN personne p ON p.id = a.personne_id JOIN utilisateur u ON u.id = c.auteur_id";
impl Caution {
    fn mode(&self) -> &'static str {
        if self.mode == "cheque" { "Chèque de caution" } else { "Caution en espèces" }
    }
    fn etat(&self) -> Markup {
        html! { @match (self.etat.as_str(), self.mois) {
            ("gardee", Some(m)) => span.att { "À encaisser en " (mois(m)) },
            ("gardee", None) => span.ok { "Gardée" },
            ("encaissee", _) => span.att { "Encaissée, à rembourser" },
            ("rendue", _) => span.sub { "Rendue" },
            ("remboursee", _) => span.sub { "Remboursée" @if self.rembourse < self.centimes { ", " (euros(self.rembourse)) } },
            _ => span.ko { "Annulée" },
        } }
    }
    fn close(&self) -> bool {
        !matches!(self.etat.as_str(), "gardee" | "encaissee")
    }
    fn ligne(&self, nom: bool) -> Markup {
        html! { button.r hx-get={"/cautions/" (self.id)} hx-target="#dlg" { div { strong { @if nom { (self.nom) } @else { (self.mode()) } } small { @if nom { (self.mode()) } @else { "Le " (date(self.le)) } br; (self.etat()) } } span.num.an[self.close()] { (euros(self.centimes)) } (ic("suite")) } }
    }
}
/// Pour la fiche.
pub async fn bloc(st: &Etat, a: &Adherent, modif: bool) -> sqlx::Result<Markup> {
    let l: Vec<Caution> = sqlx::query_as(&format!("{CAUTION} WHERE a.personne_id = $1 ORDER BY c.id DESC")).bind(a.id).fetch_all(&st.db).await?;
    Ok(html! {
        h2 { "Cautions" }
        div.g {
            @for c in &l { (c.ligne(false)) }
            @if modif { button.r.t hx-get={"/adherents/" (a.id) "/caution"} hx-target="#dlg" { "Ajouter une caution" } } @else if l.is_empty() { p.empty { "Aucune caution" } }
        }
    })
}
/// Pour l'onglet Chèques.
pub async fn toutes(st: &Etat) -> sqlx::Result<Markup> {
    let l: Vec<Caution> = sqlx::query_as(&format!("{CAUTION} WHERE c.etat IN ('gardee','encaissee') ORDER BY c.etat, c.mois NULLS LAST, p.nom, p.prenom, c.id")).fetch_all(&st.db).await?;
    Ok(html! {
        @for (e, t) in [("encaissee", "Encaissées, à rembourser"), ("gardee", "Gardées")] {
            @let g: Vec<&Caution> = l.iter().filter(|c| c.etat == e).collect();
            @if !g.is_empty() { div.gh { (t) span.num { (euros(g.iter().map(|c| c.centimes).sum())) } } div.g { @for c in &g { (c.ligne(true)) } } }
        }
        @if l.is_empty() { div.g { p.empty { "Aucune caution en cours" } } }
        p.foot { "Les cautions s'ajoutent depuis la fiche d'un adhérent. Elles ne comptent jamais dans la cotisation." }
    })
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Saisie {
    envoi: String,
    mode: String,
    montant: String,
    numero: String,
    le: String,
    mois: String,
    motif: String,
}
fn mois_possibles() -> Vec<(String, String)> {
    let d = auj().with_day(1).unwrap_or_else(auj);
    std::iter::once((String::new(), "Garder sans encaisser".to_string())).chain((0..18).map(|i| d + Months::new(i)).map(|m| (m.to_string(), mois(m)))).collect()
}
fn lire_mois(s: &str) -> Result<Option<NaiveDate>, ()> {
    if s.is_empty() { Ok(None) } else if mois_possibles().iter().any(|m| m.0 == s) { s.parse().map(Some).map_err(|_| ()) } else { Err(()) }
}
fn vue(id: i64, s: &Saisie, e: Option<&str>) -> Markup {
    feuille("Nouvelle caution", Some(&format!("/adherents/{id}/caution")), e, html! {
        input type="hidden" name="envoi" value=(s.envoi);
        div.g {
            (choix("mode", "Mode", &s.mode, &[("cheque".into(), "Chèque".into()), ("especes".into(), "Espèces".into())]))
            (champ("montant", "Montant (€)", &s.montant, "text", true)) (champ("numero", "Numéro du chèque", &s.numero, "text", false)) (champ("le", "Reçue le", &s.le, "date", true))
            (choix("mois", "Encaissement", &s.mois, &mois_possibles()))
        }
        p.foot { "La caution reste séparée de la cotisation." }
        button.p.esp { "Enregistrer" }
    })
}
pub async fn nouvelle(State(st): State<Etat>, Path(id): Path<i64>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    if un(&st.db, &c, id).await?.adhesion_id.is_none() {
        return Err(Erreur::Introuvable);
    }
    Ok(vue(id, &Saisie { envoi: jeton()[..32].into(), mode: "cheque".into(), le: auj().to_string(), ..Default::default() }, None).into_response())
}
pub async fn creer(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>, Form(s): Form<Saisie>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let adh = un(&st.db, &c, id).await?.adhesion_id.ok_or(Erreur::Introuvable)?;
    let refuser = |e: &str| Ok(a_corriger(vue(id, &s, Some(e))));
    if !matches!(s.mode.as_str(), "cheque" | "especes") || s.envoi.len() != 32 {
        return refuser("Fermez cette fenêtre et recommencez.");
    }
    let Some(m) = centimes(&s.montant).filter(|m| *m > 0) else { return refuser("Indiquez un montant, par exemple 50.") };
    let Some(le) = s.le.parse::<NaiveDate>().ok().filter(|d| *d <= auj() && *d >= auj() - Months::new(24)) else { return refuser("La date n'est pas valable.") };
    let Ok(mo) = lire_mois(&s.mois) else { return refuser("Choisissez un mois dans la liste.") };
    let mut tx = st.db.begin().await?;
    let n: Option<i64> = sqlx::query_scalar("INSERT INTO caution (adhesion_id, mode, centimes, numero, le, mois, auteur_id, envoi) VALUES ($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT (envoi) DO NOTHING RETURNING id")
        .bind(adh).bind(&s.mode).bind(m).bind(texte(&s.numero, 30)).bind(le).bind(mo).bind(u.id).bind(&s.envoi).fetch_optional(&mut *tx).await?;
    if n.is_some() {
        journal::ecrire(&mut tx, Some(u.id), "creation", "caution", n, json!({"texte": euros(m)})).await?;
    }
    tx.commit().await?;
    Ok(aller(&format!("/adherents/{id}?onglet=paiements&m=caution")))
}

fn vue_detail(c: &Caution, u: &Utilisateur, e: Option<&str>) -> Markup {
    let modif = u.peut(Action::ModifierAdherents);
    let banque = u.peut(Action::Banque);
    let ligne = |k: &str, v: Markup| html! { div.f { span { (k) } b.leger { (v) } } };
    let bouton = |a: &str, t: &str, classe: &str| html! { button class=(classe) type="button" hx-post={"/cautions/" (c.id) "/" (a)} hx-include="#fm" hx-target="#dlg" { (t) } };
    let mut ms = mois_possibles();
    if let Some(m) = c.mois.filter(|m| !ms.iter().any(|x| x.0 == m.to_string())) {
        ms.insert(1, (m.to_string(), mois(m)));
    }
    feuille(c.mode(), None, e, html! {
        div.big.centre { span.num.an[c.close()] { (euros(c.centimes)) } (c.etat()) }
        div.g {
            (ligne("Pour", html! { (c.nom) })) (ligne("Reçue le", html! { (date(c.le)) })) @if !c.numero.is_empty() { (ligne("Numéro", html! { (c.numero) })) } (ligne("Enregistrée par", html! { (c.auteur) }))
            @if !c.motif.is_empty() { (ligne("Motif", html! { (c.motif) })) }
        }
        @if c.etat == "gardee" && modif {
            (bouton("rendre", "Marquer rendue", "p esp"))
            h2 { "Encaissement" }
            div.g { (choix("mois", "Prévu", &c.mois.map(|m| m.to_string()).unwrap_or_default(), &ms)) }
            div.deux { (bouton("mois", "Changer le mois", "t")) @if banque { (bouton("encaisser", "Marquer encaissée", "t")) } }
            h2 { "Annuler une erreur de saisie" }
            div.g { (champ("motif", "Motif", "", "text", false)) }
            (bouton("annuler", "Annuler la caution", "t ko"))
        }
        @if c.etat == "encaissee" && banque {
            h2 { "Remboursement" }
            div.g { (champ("montant", "Montant remboursé (€)", &centimes_saisis(c.centimes), "text", true)) (champ("motif", "Motif", "", "text", false)) }
            p.foot { "Si vous ne remboursez pas tout, indiquez pourquoi." }
            (bouton("rembourser", "Marquer remboursée", "p esp"))
        }
        @if c.etat == "encaissee" && !banque { p.foot { "Le remboursement est réservé au trésorier et aux administrateurs." } }
    })
}
fn centimes_saisis(m: i64) -> String {
    if m % 100 == 0 { (m / 100).to_string() } else { format!("{},{:02}", m / 100, m % 100) }
}
async fn une(st: &Etat, id: i64) -> Resultat<Caution> {
    sqlx::query_as(&format!("{CAUTION} WHERE c.id = $1")).bind(id).fetch_optional(&st.db).await?.ok_or(Erreur::Introuvable)
}
pub async fn detail(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>) -> Resultat {
    Ok(vue_detail(&une(&st, id).await?, &u, None).into_response())
}
struct Passage<'a> {
    depuis: &'a str,
    vers: &'a str,
    mois: Option<NaiveDate>,
    rembourse: i64,
    motif: String,
}
/// Change l'état seulement si la caution est encore dans l'état affiché.
async fn passer(st: &Etat, u: &Utilisateur, c: Caution, p: Passage<'_>) -> Resultat {
    let mut tx = st.db.begin().await?;
    let n = sqlx::query("UPDATE caution SET etat = $1, mois = $2, rembourse = $3, motif = $4 WHERE id = $5 AND etat = $6").bind(p.vers).bind(p.mois).bind(p.rembourse).bind(&p.motif).bind(c.id).bind(p.depuis).execute(&mut *tx).await?.rows_affected();
    if n == 0 {
        drop(tx);
        return Ok(a_corriger(vue_detail(&une(st, c.id).await?, u, Some("Impossible : l'état de cette caution a changé."))));
    }
    let suite = if p.rembourse > 0 { format!(", {} remboursés", euros(p.rembourse)) } else { String::new() };
    let motif = if p.motif.is_empty() { String::new() } else { format!(", motif : {}", p.motif) };
    journal::ecrire(&mut tx, Some(u.id), "modification", "caution", Some(c.id), json!({"texte": format!("{}{suite}{motif}", euros(c.centimes)), "avant": c.etat, "apres": p.vers})).await?;
    tx.commit().await?;
    Ok(aller(&format!("/adherents/{}?onglet=paiements&m=caution", c.personne_id)))
}
type Appel = (State<Etat>, Extension<Utilisateur>, Path<i64>, Form<Saisie>);
pub async fn rendre((State(st), Extension(u), Path(id), Form(_)): Appel) -> Resultat {
    let c = une(&st, id).await?;
    let mois = c.mois;
    passer(&st, &u, c, Passage { depuis: "gardee", vers: "rendue", mois, rembourse: 0, motif: String::new() }).await
}
pub async fn encaisser((State(st), Extension(u), Path(id), Form(_)): Appel) -> Resultat {
    let c = une(&st, id).await?;
    let mois = c.mois;
    passer(&st, &u, c, Passage { depuis: "gardee", vers: "encaissee", mois, rembourse: 0, motif: String::new() }).await
}
pub async fn changer_mois((State(st), Extension(u), Path(id), Form(s)): Appel) -> Resultat {
    let c = une(&st, id).await?;
    let Ok(mois) = lire_mois(&s.mois) else { return Ok(a_corriger(vue_detail(&c, &u, Some("Choisissez un mois dans la liste.")))) };
    passer(&st, &u, c, Passage { depuis: "gardee", vers: "gardee", mois, rembourse: 0, motif: String::new() }).await
}
pub async fn annuler((State(st), Extension(u), Path(id), Form(s)): Appel) -> Resultat {
    let c = une(&st, id).await?;
    let motif = texte(&s.motif, 200);
    if motif.is_empty() {
        return Ok(a_corriger(vue_detail(&c, &u, Some("Indiquez un motif."))));
    }
    let mois = c.mois;
    passer(&st, &u, c, Passage { depuis: "gardee", vers: "annulee", mois, rembourse: 0, motif }).await
}
pub async fn rembourser((State(st), Extension(u), Path(id), Form(s)): Appel) -> Resultat {
    let c = une(&st, id).await?;
    let motif = texte(&s.motif, 200);
    let refuser = |e: &str| Ok(a_corriger(vue_detail(&c, &u, Some(e))));
    let Some(m) = centimes(&s.montant).filter(|m| (1..=c.centimes).contains(m)) else { return refuser("Le montant doit être entre 0,01 € et celui de la caution.") };
    if m < c.centimes && motif.is_empty() {
        return refuser("Indiquez pourquoi la caution n'est pas remboursée en entier.");
    }
    let mois = c.mois;
    passer(&st, &u, c, Passage { depuis: "encaissee", vers: "remboursee", mois, rembourse: m, motif }).await
}

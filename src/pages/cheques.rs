//! Chèques à déposer, puis suivi des dépôts en banque.
use axum::extract::{Extension, Path, State};
use axum::response::IntoResponse;
use axum_extra::extract::{Form, Query};
use chrono::{Datelike, NaiveDate};
use maud::{Markup, html};
use serde::Deserialize;
use serde_json::json;

use super::adherents::auj;
use super::paiements::{PAIEMENT, Paiement, entete};
use crate::droits::{Action, Utilisateur};
use crate::erreurs::{Erreur, Resultat};
use crate::metier::{euros, mois, normaliser};
use crate::vues::{Cadre, a_corriger, aller, champ, date, feuille, ic};
use crate::{Etat, journal};

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Demande {
    vue: String,
    m: Option<String>,
}
fn total<'a>(l: impl IntoIterator<Item = &'a Paiement>) -> i64 {
    l.into_iter().map(|p| p.centimes).sum()
}
fn groupes<K: PartialEq>(l: Vec<Paiement>, cle: impl Fn(&Paiement) -> K) -> Vec<(K, Vec<Paiement>)> {
    let mut g: Vec<(K, Vec<Paiement>)> = vec![];
    for p in l {
        let k = cle(&p);
        match g.last_mut() {
            Some(x) if x.0 == k => x.1.push(p),
            _ => g.push((k, vec![p])),
        }
    }
    g
}
fn detail(p: &Paiement) -> Markup {
    html! { div { strong { (p.pour) } small { @if p.numero.is_empty() { "Chèque" } @else { "N° " (p.numero) } @if !p.banque.is_empty() { ", " (p.banque) } } } }
}
pub async fn liste(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Query(d): Query<Demande>) -> Resultat {
    let deposes = d.vue == "deposes";
    let cautions = d.vue == "cautions";
    let attente: Vec<Paiement> = sqlx::query_as(&format!("{PAIEMENT} WHERE r.mode = 'cheque' AND r.etat = 'recu' ORDER BY r.mois, r.id")).fetch_all(&st.db).await?;
    let banque = u.peut(Action::Banque);
    let courant = auj().with_day(1).unwrap_or_else(auj);
    let cadre = Cadre::charger(&st, &u, "cheques", d.m).await?;
    let onglets = html! {
        (entete(&u, "cheques", html! {}))
        div.cs role="group" aria-label="Chèques" {
            a href="/cheques" aria-current=[(!deposes && !cautions).then_some("true")] { "À déposer (" (attente.len()) ")" }
            a href="/cheques?vue=deposes" aria-current=[deposes.then_some("true")] { "Déposés" }
            a href="/cheques?vue=cautions" aria-current=[cautions.then_some("true")] { "Cautions" }
        }
    };
    if cautions {
        let l = super::cautions::toutes(&st).await?;
        return Ok(cadre.page("Cautions", html! { (onglets) (l) }).into_response());
    }
    if deposes {
        let l: Vec<Paiement> = sqlx::query_as(&format!("{PAIEMENT} WHERE r.remise_id IN (SELECT id FROM remise ORDER BY id DESC LIMIT 50) ORDER BY r.remise_id DESC, r.id")).fetch_all(&st.db).await?;
        let g = groupes(l, |p| (p.remise_id, p.remis_le));
        return Ok(cadre.page("Chèques", html! {
            (onglets)
            @if g.is_empty() { div.g { p.empty { "Aucun dépôt enregistré" } } }
            @for ((id, le), l) in &g {
                div.gh { @if let Some(d) = le { "Dépôt du " (date(*d)) } span.num { (euros(total(l))) } }
                div.g {
                    @for p in l { button.r hx-get={"/paiements/" (p.id)} hx-target="#dlg" { (detail(p)) span.e { span.num.an[!p.compte()] { (euros(p.centimes)) } br; small { (p.etat()) } } (ic("suite")) } }
                    @if let (true, Some(id)) = (banque && l.iter().any(|p| p.etat == "remis"), id) { button.r.t hx-post={"/cheques/encaisser/" (id)} hx-target="#dlg" { "Marquer ce dépôt encaissé" } }
                }
            }
        }).into_response());
    }
    let g = groupes(attente, |p| p.mois);
    Ok(cadre.page("Chèques", html! {
        (onglets)
        label.s { (ic("chercher")) input type="search" data-chercher="#gens" placeholder="Nom ou prénom" aria-label="Rechercher" autocomplete="off"; }
        form #lot data-mot="chèque" hx-get="/cheques/deposer" hx-target="#dlg" {
            div.cnt.esp { span { (g.iter().map(|x| x.1.len()).sum::<usize>()) " à déposer" b #coches {} } @if banque && !g.is_empty() { button.t type="button" data-tout="#gens" { "Tout cocher" } } }
            div #gens {
                @for (m, l) in &g {
                    @let echu = m.is_some_and(|m| m <= courant);
                    section {
                        div.gh { @if let Some(m) = m { (mois(*m)) } span.num { (euros(total(l))) } }
                        div.g { @for p in l { div.r data-texte=(normaliser(&p.pour)) {
                            @if banque { input type="checkbox" name="ids" value=(p.id) data-centimes=(p.centimes) checked[echu] aria-label={"Déposer le chèque de " (p.pour)}; }
                            button.lg type="button" hx-get={"/paiements/" (p.id)} hx-target="#dlg" { (detail(p)) span.num { (euros(p.centimes)) } (ic("suite")) }
                        } } }
                    }
                }
                div.g { p.empty hidden[!g.is_empty()] { "Aucun chèque en attente" } }
            }
            @if banque && !g.is_empty() { div.stk { button.p #go disabled { "Cochez au moins un chèque" } } }
        }
        @if !banque { p.foot { "Le dépôt en banque est réservé au trésorier et aux administrateurs." } }
    }).into_response())
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Lot {
    ids: Vec<i64>,
    le: String,
}
async fn choisis(c: &mut sqlx::PgConnection, ids: &[i64], verrou: &str) -> sqlx::Result<Vec<Paiement>> {
    sqlx::query_as(&format!("{PAIEMENT} WHERE r.id = ANY($1) AND r.etat = 'recu' ORDER BY r.id {verrou}")).bind(ids).fetch_all(c).await
}
fn vue(l: &[Paiement], le: &str, e: Option<&str>) -> Markup {
    let s = if l.len() > 1 { "s" } else { "" };
    feuille("Dépôt en banque", Some("/cheques/deposer"), e, html! {
        div.big.centre { span.num { (euros(total(l))) } span.sub { (l.len()) " chèque" (s) } }
        @for p in l { input type="hidden" name="ids" value=(p.id); }
        div.g { (champ("le", "Déposé le", le, "date", true)) }
        h2 { "Chèques" }
        div.g { @for p in l { div.f { span { (p.pour) @if !p.numero.is_empty() { br; small { "N° " (p.numero) } } } b.num.leger { (euros(p.centimes)) } } } }
        button.p.esp { "Confirmer le dépôt" }
        p.foot { "Un chèque déposé ne s'annule plus. S'il est refusé par la banque, il se marque « rejeté »." }
    })
}
pub async fn confirmer(State(st): State<Etat>, Query(lot): Query<Lot>) -> Resultat {
    let l = choisis(&mut *st.db.acquire().await?, &lot.ids, "").await?;
    if l.is_empty() {
        return Err(Erreur::Introuvable);
    }
    Ok(vue(&l, &auj().to_string(), None).into_response())
}
pub async fn deposer(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Form(mut lot): Form<Lot>) -> Resultat {
    lot.ids.sort_unstable();
    lot.ids.dedup();
    let mut tx = st.db.begin().await?;
    let l = choisis(&mut tx, &lot.ids, "FOR UPDATE OF r").await?;
    if lot.ids.is_empty() {
        return Err(Erreur::Introuvable);
    }
    if l.len() != lot.ids.len() {
        return Ok(a_corriger(vue(&l, &lot.le, Some("Un de ces chèques vient d'être déposé ou annulé. Vérifiez la liste ci-dessous avant de confirmer."))));
    }
    let Some(le) = lot.le.parse::<NaiveDate>().ok().filter(|d| *d <= auj() && l.iter().all(|p| *d >= p.le)) else {
        return Ok(a_corriger(vue(&l, &lot.le, Some("La date doit être entre la réception des chèques et aujourd'hui."))));
    };
    let r: i64 = sqlx::query_scalar("INSERT INTO remise (le, auteur_id) VALUES ($1,$2) RETURNING id").bind(le).bind(u.id).fetch_one(&mut *tx).await?;
    sqlx::query("UPDATE reglement SET etat = 'remis', remise_id = $1 WHERE id = ANY($2)").bind(r).bind(&lot.ids).execute(&mut *tx).await?;
    journal::ecrire(&mut tx, Some(u.id), "depot", "remise", Some(r), json!({"texte": format!("{} chèques, {}", l.len(), euros(total(&l))), "cheques": lot.ids})).await?;
    tx.commit().await?;
    Ok(aller("/cheques?vue=deposes&m=depot"))
}
pub async fn encaisser(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>) -> Resultat {
    let mut tx = st.db.begin().await?;
    let n = sqlx::query("UPDATE reglement SET etat = 'encaisse' WHERE remise_id = $1 AND etat = 'remis'").bind(id).execute(&mut *tx).await?.rows_affected();
    if n == 0 {
        return Err(Erreur::Introuvable);
    }
    journal::ecrire(&mut tx, Some(u.id), "encaissement", "remise", Some(id), json!({"texte": format!("{n} chèques")})).await?;
    tx.commit().await?;
    Ok(aller("/cheques?vue=deposes&m=encaisse"))
}

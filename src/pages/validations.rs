//! Licences et documents médicaux, à l'unité ou en lot.
use axum::extract::{Extension, Path, State};
use axum::response::IntoResponse;
use axum_extra::extract::{Form, Query};
use chrono::NaiveDate;
use maud::{Markup, html};
use serde::Deserialize;
use serde_json::json;

use super::adherents::{Adherent, Contexte, auj, inscrits, un};
use crate::droits::{Action, Utilisateur};
use crate::erreurs::{Erreur, Resultat};
use crate::metier::{age, euros};
use crate::vues::{Cadre, a_corriger, aller, feuille, ic, initiales};
use crate::{Etat, journal};

#[derive(Clone, Copy, PartialEq)]
enum Genre {
    Licences,
    Documents,
}
impl Genre {
    fn lire(s: &str) -> Resultat<Genre> {
        match s {
            "licences" => Ok(Genre::Licences),
            "documents" => Ok(Genre::Documents),
            _ => Err(Erreur::Introuvable),
        }
    }
    fn code(self) -> &'static str {
        if self == Genre::Licences { "licences" } else { "documents" }
    }
    fn fait(self, a: &Adherent) -> bool {
        if self == Genre::Licences { a.licence.is_some() } else { a.doc_type.is_some() }
    }
    fn options(self, c: &Contexte) -> Vec<String> {
        match self {
            Genre::Documents => vec!["Certificat".into(), "Attestation".into()],
            Genre::Licences => c.licences(),
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Demande {
    cours: String,
    m: Option<String>,
}
pub async fn liste(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(genre): Path<String>, Query(d): Query<Demande>) -> Resultat {
    let g = Genre::lire(&genre)?;
    let c = Contexte::charger(&st.db).await?;
    let mut tous = inscrits(&st.db, &c).await?;
    tous.sort_by_key(|a| a.cle());
    let n = |g: Genre| tous.iter().filter(|a| !g.fait(a)).count();
    let l: Vec<&Adherent> = tous.iter().filter(|a| !g.fait(a) && (d.cours.is_empty() || c.categorie(a.naissance).is_some_and(|k| k.cours == d.cours))).collect();
    let (deposes, l): (Vec<&Adherent>, Vec<&Adherent>) = l.into_iter().partition(|a| g == Genre::Documents && a.depose);
    let libres = if g == Genre::Documents && u.peut(Action::VoirSante) { super::documents::a_rattacher(&st).await? } else { vec![] };
    let url = format!("/validations/{}", g.code());
    let lien = |k: &str| format!("{url}?{}", serde_html_form::to_string([("cours", k)]).unwrap_or_default());
    let cadre = Cadre::charger(&st, &u, "validations", d.m).await?;
    Ok(cadre.page("Licences et certificats", html! {
        h1 { "Licences et certificats" }
        div.seg role="group" aria-label="Type" {
            a href="/validations/licences" aria-current=[(g == Genre::Licences).then_some("true")] { "Licences (" (n(Genre::Licences)) ")" }
            a href="/validations/documents" aria-current=[(g == Genre::Documents).then_some("true")] { "Certificats (" (n(Genre::Documents)) ")" }
        }
        label.s { (ic("chercher")) input type="search" data-chercher="#gens" placeholder="Nom ou prénom" aria-label="Rechercher" autocomplete="off"; }
        div.cs role="group" aria-label="Cours" {
            a href=(url) aria-current=[d.cours.is_empty().then_some("true")] { "Tous" }
            @for k in c.cours() { a href=(lien(k)) aria-current=[(d.cours == k).then_some("true")] { (k) } }
        }
        (super::documents::vue_a_rattacher(&libres))
        @if !deposes.is_empty() {
            h2 { "Déposés en ligne, à vérifier" }
            div.g { @for a in &deposes {
                @let t = html! { (initiales(&a.prenom, &a.nom)) div { strong { (a.prenom) " " (a.nom) } small { (age(auj(), a.naissance)) " ans" @if let Some(l) = &a.lieu { ", " (l) } } } };
                @if u.peut(Action::VoirSante) { button.r hx-get={"/adherents/" (a.id) "/documents"} hx-target="#dlg" { (t) (ic("suite")) } } @else { a.r href={"/adherents/" (a.id) "?onglet=dossier"} { (t) (ic("suite")) } }
            } }
            h2 { "Encore manquants" }
        }
        form #lot hx-get={(url) "/confirmer"} hx-target="#dlg" {
            div.cnt { span { (l.len()) " à valider" b #coches {} } @if !l.is_empty() { button.t type="button" data-tout="#gens" { "Tout cocher" } } }
            div.g #gens {
                @for a in &l { label.r data-texte={(a.cle()) " " (a.cle())} {
                    input type="checkbox" name="ids" value=(a.adhesion_id.unwrap_or(0)) id={"v" (a.id)};
                    (initiales(&a.prenom, &a.nom))
                    div { strong { (a.prenom) " " (a.nom) } small { (age(auj(), a.naissance)) " ans" @if let Some(l) = &a.lieu { ", " (l) } @if g == Genre::Licences { @if let Some(f) = a.federation.as_deref().filter(|f| !f.is_empty()) { ", " (f) } } @if a.reste() > 0 { ", reste " (euros(a.reste())) } } }
                } }
                p.empty hidden[!l.is_empty()] { "Tout est en règle" }
            }
            @if !l.is_empty() { div.stk { button.p #go disabled { "Cochez au moins une personne" } } }
        }
    }).into_response())
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Lot {
    ids: Vec<i64>,
    choix: String,
    le: String,
    numero: String,
}

fn vue(g: Genre, c: &Contexte, l: &[&Adherent], lot: &Lot, e: Option<&str>) -> Markup {
    let seul = if let [a] = l { Some(*a) } else { None };
    let a_faire = l.iter().filter(|a| seul.is_some() || !g.fait(a)).count();
    let deja = l.len() - a_faire;
    let options = g.options(c);
    let actuel = seul.and_then(|a| if g == Genre::Licences { a.licence.clone() } else { a.doc_type.clone() });
    // Licence demandée à l'inscription, si elle est la même pour tous.
    let mut prevues: Vec<&str> = l.iter().filter(|a| g == Genre::Licences && !g.fait(a)).filter_map(|a| a.federation.as_deref()).filter(|f| !f.is_empty()).collect();
    prevues.sort_unstable();
    prevues.dedup();
    let prevue = if let [p] = prevues[..] { Some(p.to_string()).filter(|x| options.contains(x)) } else { None };
    let melange = prevues.len() > 1;
    let choisi = Some(lot.choix.clone()).filter(|x| options.contains(x)).or(actuel.clone()).or(prevue).unwrap_or_else(|| options[0].clone());
    let s = if a_faire > 1 { "s" } else { "" };
    let titre = if g == Genre::Licences { "Licence" } else { "Document médical" };
    feuille(titre, Some(&format!("/validations/{}", g.code())), e, html! {
        p.msg {
            @if let Some(a) = seul { (a.prenom) " " (a.nom) }
            @else { b { (a_faire) } " à valider." @if deja > 0 { " " (deja) " déjà en règle, ignoré" @if deja > 1 { "s" } "." } }
        }
        @for a in l { input type="hidden" name="ids" value=(a.adhesion_id.unwrap_or(0)); }
        fieldset.seg { legend.cache { "Type" } @for o in &options { label { input type="radio" name="choix" value=(o) checked[*o == choisi]; span { (o) } } } }
        @if melange { p.msg.att { "Ces personnes n'ont pas toutes demandé la même licence. La licence choisie ici les remplacera, et son prix sera recalculé." } }
        div.g {
            label.f { span { (if g == Genre::Licences { "Validée le" } else { "Reçu le" }) } input type="date" name="le" required value=(if lot.le.is_empty() { auj().to_string() } else { lot.le.clone() }); }
            @if let (Some(a), Genre::Licences) = (seul, g) { label.f { span { "Numéro" } input name="numero" value=(a.licence_numero.as_deref().unwrap_or("")) placeholder="Facultatif" autocomplete="off"; } }
        }
        @if seul.is_none() { h2 { "Personnes" } div.g { @for a in l { @if !g.fait(a) { div.f { span { (a.prenom) " " (a.nom) } } } } } }
        button.p.esp disabled[a_faire == 0] { @if seul.is_some() { "Enregistrer" } @else if g == Genre::Licences { "Valider " (a_faire) " licence" (s) } @else { "Marquer " (a_faire) " reçu" (s) } }
        @if actuel.is_some() { button.t.ko.esp type="button" hx-post={"/validations/" (g.code()) "/retirer"} hx-include="#fm" hx-target="#dlg" { "Retirer la validation" } }
    })
}
async fn choisis(st: &Etat, c: &Contexte, ids: &[i64]) -> Resultat<Vec<Adherent>> {
    let mut l = inscrits(&st.db, c).await?;
    l.retain(|a| a.adhesion_id.is_some_and(|i| ids.contains(&i)));
    l.sort_by_key(|a| a.cle());
    Ok(l)
}
pub async fn confirmer(State(st): State<Etat>, Path(genre): Path<String>, Query(lot): Query<Lot>) -> Resultat {
    let g = Genre::lire(&genre)?;
    let c = Contexte::charger(&st.db).await?;
    let l = choisis(&st, &c, &lot.ids).await?;
    if l.is_empty() {
        return Err(Erreur::Introuvable);
    }
    Ok(vue(g, &c, &l.iter().collect::<Vec<_>>(), &Lot::default(), None).into_response())
}
pub async fn une(State(st): State<Etat>, Path((id, genre)): Path<(i64, String)>) -> Resultat {
    let g = Genre::lire(&genre)?;
    let c = Contexte::charger(&st.db).await?;
    let a = un(&st.db, &c, id).await?;
    if a.adhesion_id.is_none() {
        return Err(Erreur::Introuvable);
    }
    Ok(vue(g, &c, &[&a], &Lot::default(), None).into_response())
}

pub async fn valider(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(genre): Path<String>, Form(mut lot): Form<Lot>) -> Resultat {
    let g = Genre::lire(&genre)?;
    let c = Contexte::charger(&st.db).await?;
    lot.ids.sort_unstable();
    lot.ids.dedup();
    let l = choisis(&st, &c, &lot.ids).await?;
    if l.is_empty() || l.len() != lot.ids.len() {
        // Une seule personne inconnue ou d'une autre saison : tout le lot est refusé.
        return Err(Erreur::Introuvable);
    }
    let refuser = |e: &str| Ok(a_corriger(vue(g, &c, &l.iter().collect::<Vec<_>>(), &lot, Some(e))));
    if !g.options(&c).contains(&lot.choix) {
        return refuser("Choisissez une valeur dans la liste.");
    }
    let Some(le) = lot.le.parse::<NaiveDate>().ok().filter(|d| *d <= auj() && age(auj(), *d) < 3) else { return refuser("Cette date n'est pas valable.") };
    let numero: String = lot.numero.trim().chars().filter(|x| !x.is_control()).take(40).collect();
    let seul = l.len() == 1;
    let mut tx = st.db.begin().await?;
    let mut fait = 0;
    for id in &lot.ids {
        // Relu sous verrou : une licence validée par quelqu'un d'autre entre-temps n'est pas écrasée par un lot.
        let (personne, licence, doc): (i64, Option<String>, Option<String>) =
            sqlx::query_as("SELECT personne_id, licence, doc_type FROM adhesion WHERE id = $1 FOR UPDATE").bind(id).fetch_one(&mut *tx).await?;
        let avant = if g == Genre::Licences { licence } else { doc };
        if avant.is_some() && !seul {
            continue;
        }
        if g == Genre::Licences {
            sqlx::query("UPDATE adhesion SET licence=$1, licence_le=$2, licence_numero=CASE WHEN $3 THEN $4 ELSE licence_numero END WHERE id=$5")
                .bind(&lot.choix).bind(le).bind(seul).bind(&numero).bind(id).execute(&mut *tx).await?;
            // La fédération a changé depuis l'inscription : le prix de la licence suit.
            let a = l.iter().find(|a| a.adhesion_id == Some(*id)).ok_or(Erreur::Introuvable)?;
            if a.federation.as_deref() != Some(lot.choix.as_str()) {
                sqlx::query("UPDATE adhesion SET federation = $1 WHERE id = $2").bind(&lot.choix).bind(id).execute(&mut *tx).await?;
                super::saisie::poser_lignes(&mut tx, *id, "licence", &c.lignes_licence(a.naissance, &lot.choix, a.licence_offerte == Some(true))).await?;
            }
        } else {
            sqlx::query("UPDATE adhesion SET doc_type=$1, doc_le=$2 WHERE id=$3").bind(&lot.choix).bind(le).bind(id).execute(&mut *tx).await?;
        }
        journal::ecrire(&mut tx, Some(u.id), "validation", g.code(), Some(personne), json!({"avant": avant, "apres": lot.choix, "le": le, "saison": c.saison, "lot": !seul})).await?;
        fait += 1;
    }
    tx.commit().await?;
    let p = l[0].id;
    Ok(aller(&match (g, seul) {
        (Genre::Licences, true) => format!("/adherents/{p}?onglet=dossier&m=licence"),
        (Genre::Documents, true) => format!("/adherents/{p}?onglet=dossier&m=document"),
        _ if fait == 0 => format!("/validations/{}", g.code()),
        (Genre::Licences, false) => "/validations/licences?m=licences".into(),
        (Genre::Documents, false) => "/validations/documents?m=documents".into(),
    }))
}
pub async fn retirer(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(genre): Path<String>, Form(lot): Form<Lot>) -> Resultat {
    let g = Genre::lire(&genre)?;
    let c = Contexte::charger(&st.db).await?;
    let l = choisis(&st, &c, &lot.ids).await?;
    let [a] = &l[..] else { return Err(Erreur::Introuvable) };
    let sql = if g == Genre::Licences { "UPDATE adhesion SET licence=NULL, licence_le=NULL, licence_numero='' WHERE id=$1" } else { "UPDATE adhesion SET doc_type=NULL, doc_le=NULL WHERE id=$1" };
    let mut tx = st.db.begin().await?;
    sqlx::query(sql).bind(a.adhesion_id).execute(&mut *tx).await?;
    if g == Genre::Documents {
        // Les fichiers gardés redeviennent à vérifier.
        sqlx::query("UPDATE document SET etat = 'attente' WHERE personne_id = $1 AND saison_id = $2").bind(a.id).bind(c.saison_id).execute(&mut *tx).await?;
    }
    let avant = if g == Genre::Licences { &a.licence } else { &a.doc_type };
    journal::ecrire(&mut tx, Some(u.id), "retrait", g.code(), Some(a.id), json!({"avant": avant, "saison": c.saison})).await?;
    tx.commit().await?;
    Ok(aller(&format!("/adherents/{}?onglet=dossier&m=retire", a.id)))
}

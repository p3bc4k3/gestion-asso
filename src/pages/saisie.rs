//! Création, modification et réinscription d'un adhérent.
use axum::extract::{Extension, Path, Query, State};
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use axum::Form;
use chrono::NaiveDate;
use maud::{Markup, html};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sqlx::PgConnection;

use super::adherents::{ADHERENT, Adherent, Contexte, auj, un};
use super::utilisateurs::email_valable;
use crate::droits::Utilisateur;
use crate::erreurs::{Erreur, Resultat};
use crate::metier::{age, centimes, euros, lignes_cotisation, trouve};
use crate::vues::{Cadre, a_corriger, aller, champ, choix, coche, feuille, ic, initiales, revenir};
use crate::{Etat, journal};

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Saisie {
    pub famille: String,
    pub version: String,
    pub nom: String,
    pub prenom: String,
    pub naissance: String,
    pub sexe: String,
    pub grade: String,
    pub lieu: String,
    pub tel: String,
    pub responsable: String,
    pub tel1: String,
    pub tel2: String,
    pub email: String,
    pub email2: String,
    pub adresse: String,
    pub code_postal: String,
    pub ville: String,
    pub pass_code: String,
    pub federation: String,
    pub licence_offerte: Option<String>,
    /// Personne déjà connue (réinscription), pour le calcul de la fratrie.
    pub personne: String,
    pub reglement: Option<String>,
    pub droit_image: Option<String>,
    pub image_reseaux: Option<String>,
}
impl From<&Adherent> for Saisie {
    fn from(a: &Adherent) -> Self {
        let oui = |b: Option<bool>| (b == Some(true)).then(|| "1".to_string());
        Saisie {
            famille: a.famille_id.to_string(),
            version: a.version.to_string(),
            nom: a.nom.clone(),
            prenom: a.prenom.clone(),
            naissance: a.naissance.to_string(),
            sexe: a.sexe.clone(),
            grade: a.grade.clone(),
            lieu: a.lieu_id.map(|l| l.to_string()).unwrap_or_default(),
            tel: a.tel.clone(),
            responsable: a.responsable.clone(),
            tel1: a.tel1.clone(),
            tel2: a.tel2.clone(),
            email: a.email.clone(),
            email2: a.email2.clone(),
            adresse: a.adresse.clone(),
            code_postal: a.code_postal.clone(),
            ville: a.ville.clone(),
            pass_code: a.pass_code.clone().unwrap_or_default(),
            federation: a.federation.clone().unwrap_or_default(),
            licence_offerte: oui(a.licence_offerte),
            personne: a.id.to_string(),
            reglement: oui(a.reglement),
            droit_image: oui(a.droit_image),
            image_reseaux: oui(a.image_reseaux),
        }
    }
}

pub struct Valide {
    s: Saisie,
    naissance: NaiveDate,
    lieu: i64,
}
#[allow(clippy::result_large_err)]
pub fn valider(mut s: Saisie, c: &Contexte) -> Result<Valide, (Saisie, String)> {
    for (v, max) in [
        (&mut s.nom, 80), (&mut s.prenom, 80), (&mut s.tel, 30), (&mut s.responsable, 120), (&mut s.tel1, 30), (&mut s.tel2, 30),
        (&mut s.adresse, 200), (&mut s.code_postal, 12), (&mut s.ville, 80), (&mut s.pass_code, 40), (&mut s.email, 200), (&mut s.email2, 200),
    ] {
        *v = v.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|x| !x.is_control()).take(max).collect();
    }
    let erreur = |s: &Saisie, m: &str| Err((s.clone(), m.to_string()));
    if s.nom.is_empty() || s.prenom.is_empty() {
        return erreur(&s, "Indiquez le nom et le prénom.");
    }
    let Ok(naissance) = s.naissance.parse::<NaiveDate>() else { return erreur(&s, "La date de naissance n'est pas valable.") };
    if naissance > auj() || age(auj(), naissance) > 120 {
        return erreur(&s, "La date de naissance n'est pas valable.");
    }
    let Some(lieu) = s.lieu.parse::<i64>().ok().filter(|l| c.lieux.iter().any(|x| x.0 == *l)) else { return erreur(&s, "Choisissez un lieu.") };
    let Some(email) = email_valable(&s.email) else { return erreur(&s, "L'adresse e-mail n'est pas valable.") };
    s.email = email;
    if !s.email2.is_empty() {
        let Some(email) = email_valable(&s.email2) else { return erreur(&s, "Le second e-mail n'est pas valable.") };
        s.email2 = email;
    }
    if !["", "F", "M"].contains(&s.sexe.as_str()) {
        s.sexe.clear();
    }
    if !s.grade.is_empty() && !c.grades.contains(&s.grade) {
        return erreur(&s, "Ce grade n'existe pas.");
    }
    if !s.federation.is_empty() && !c.licences().contains(&s.federation) {
        return erreur(&s, "Cette licence n'existe pas.");
    }
    if age(auj(), naissance) < 18 && (s.responsable.is_empty() || (s.tel1.is_empty() && s.tel2.is_empty())) {
        return erreur(&s, "Pour un mineur, indiquez le responsable et au moins un téléphone.");
    }
    Ok(Valide { s, naissance, lieu })
}

fn champs(s: &Saisie, c: &Contexte, inscription: bool) -> Markup {
    let vide = || ("".to_string(), "Choisir".to_string());
    let grades: Vec<_> = std::iter::once(vide()).chain(c.grades.iter().map(|g| (g.clone(), g.clone()))).collect();
    let lieux: Vec<_> = std::iter::once(vide()).chain(c.lieux.iter().map(|l| (l.0.to_string(), l.1.clone()))).collect();
    let licences: Vec<_> = std::iter::once((String::new(), "Aucune".to_string()))
        .chain(c.licences().into_iter().map(|f| {
            let p = c.prix.get(&f).copied().unwrap_or(0);
            (f.clone(), if p > 0 { format!("{f}, {}", euros(p)) } else { f })
        }))
        .collect();
    let sexes = [vide(), ("F".into(), "Féminin".into()), ("M".into(), "Masculin".into())];
    html! {
        input type="hidden" name="famille" value=(s.famille);
        input type="hidden" name="version" value=(s.version);
        h2 { "Adhérent" }
        div.g {
            (champ("prenom", "Prénom", &s.prenom, "text", true)) (champ("nom", "Nom", &s.nom, "text", true))
            (champ("naissance", "Naissance", &s.naissance, "date", true)) (choix("sexe", "Sexe", &s.sexe, &sexes))
            @if !c.grades.is_empty() { (choix("grade", "Grade", &s.grade, &grades)) }
            (choix("lieu", "Lieu principal", &s.lieu, &lieux)) (champ("tel", "Téléphone", &s.tel, "tel", false))
        }
        h2 { "Responsable" }
        div.g { (champ("responsable", "Nom", &s.responsable, "text", false)) (champ("tel1", "Téléphone 1", &s.tel1, "tel", false)) (champ("tel2", "Téléphone 2", &s.tel2, "tel", false)) }
        h2 { "Coordonnées de la famille" }
        div.g { (champ("email", "E-mail", &s.email, "email", true)) (champ("email2", "Autre e-mail", &s.email2, "email", false)) (champ("adresse", "Adresse", &s.adresse, "text", false)) (champ("code_postal", "Code postal", &s.code_postal, "text", false)) (champ("ville", "Ville", &s.ville, "text", false)) }
        h2 { "Licence" }
        div.g { (choix("federation", "Licence", &s.federation, &licences)) (coche("licence_offerte", "Licence offerte", s.licence_offerte.is_some(), false)) }
        h2 { (if inscription { "À confirmer pour " } else { "Inscription " }) (c.saison) }
        div.g { (coche("reglement", "Règlement intérieur accepté", s.reglement.is_some(), inscription)) (coche("droit_image", "Image : usage standard autorisé", s.droit_image.is_some(), false)) (coche("image_reseaux", "Image : réseaux sociaux autorisés", s.image_reseaux.is_some(), false)) (champ("pass_code", "Code Pass'Sport", &s.pass_code, "text", false)) }
        @if inscription {
            input type="hidden" name="personne" value=(s.personne);
            div hx-post="/adherents/calcul" hx-trigger="load, change from:#fm" hx-include="#fm" hx-target="this" {}
        }
    }
}

/// Erreurs attendues pendant l'enregistrement, à distinguer d'une panne.
pub enum Echec {
    Refus(String),
    Panne(Erreur),
}
impl<E: Into<Erreur>> From<E> for Echec {
    fn from(e: E) -> Self {
        Echec::Panne(e.into())
    }
}
fn refus<T>(m: impl Into<String>) -> Result<T, Echec> {
    Err(Echec::Refus(m.into()))
}
fn doublon(e: &sqlx::Error) -> bool {
    e.as_database_error().is_some_and(|d| d.is_unique_violation())
}

/// Remplace les lignes d'un genre et rend leur total.
pub async fn poser_lignes(c: &mut PgConnection, adhesion: i64, genre: &str, lignes: &[(String, i64)]) -> sqlx::Result<i64> {
    sqlx::query("DELETE FROM adhesion_ligne WHERE adhesion_id = $1 AND genre = $2").bind(adhesion).bind(genre).execute(&mut *c).await?;
    for (t, m) in lignes {
        sqlx::query("INSERT INTO adhesion_ligne (adhesion_id, genre, libelle, centimes) VALUES ($1,$2,$3,$4)").bind(adhesion).bind(genre).bind(t).bind(m).execute(&mut *c).await?;
    }
    Ok(lignes.iter().map(|l| l.1).sum())
}
async fn total(c: &mut PgConnection, adhesion: i64) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT coalesce(sum(centimes), 0)::bigint FROM adhesion_ligne WHERE adhesion_id = $1").bind(adhesion).fetch_one(c).await
}
/// Applique les tarifs du jour à une inscription existante. Ne rend un montant que s'il change.
pub async fn recalculer(tx: &mut PgConnection, c: &Contexte, auteur: i64, a: &Adherent) -> sqlx::Result<Option<i64>> {
    let Some(adh) = a.adhesion_id else { return Ok(None) };
    poser_lignes(tx, adh, "cotisation", &lignes_cotisation(&c.tarif, &c.situation(a.naissance, &a.grade, a.fratrie == Some(true), a.pass()))).await?;
    poser_lignes(tx, adh, "licence", &c.lignes_licence(a.naissance, a.federation.as_deref().unwrap_or(""), a.licence_offerte == Some(true))).await?;
    // Un ajustement décidé pour cette personne est conservé.
    let du = total(tx, adh).await?;
    if du == a.du {
        return Ok(None);
    }
    journal::ecrire(tx, Some(auteur), "recalcul", "personne", Some(a.id), json!({"cotisation": [a.du, du]})).await?;
    Ok(Some(du))
}
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct Ajustement {
    /// Montant dû affiché à l'ouverture : refuse d'écraser un changement fait entre-temps.
    avant: i64,
    montant: String,
    motif: String,
}
/// Montant sans l'ajustement, puis motif de l'ajustement en cours.
async fn tarif_normal(c: &mut PgConnection, adhesion: i64) -> sqlx::Result<(i64, Option<String>)> {
    sqlx::query_as("SELECT coalesce(sum(centimes) FILTER (WHERE genre <> 'ajustement'), 0)::bigint, max(motif) FILTER (WHERE genre = 'ajustement') FROM adhesion_ligne WHERE adhesion_id = $1").bind(adhesion).fetch_one(c).await
}
async fn vue_ajuster(st: &Etat, a: &Adherent, s: Option<&Ajustement>, e: Option<&str>) -> Resultat<Markup> {
    let (normal, motif) = tarif_normal(&mut *st.db.acquire().await?, a.adhesion_id.ok_or(Erreur::Introuvable)?).await?;
    let montant = s.map_or_else(|| euros(a.du).replace([' ', '\u{a0}', '\u{202f}', '€'], ""), |s| s.montant.clone());
    Ok(feuille("Montant dû", Some(&format!("/adherents/{}/montant", a.id)), e, html! {
        input type="hidden" name="avant" value=(a.du);
        p.msg { (a.prenom) " " (a.nom) }
        div.g {
            div.f { span { "Tarif normal" } b.num.leger { (euros(normal)) } }
            @if a.paye > 0 { div.f { span { "Déjà payé" } b.num.leger { (euros(a.paye)) } } }
        }
        label.amt { span.cache { "Nouveau montant dû, en euros" } input name="montant" inputmode="decimal" required value=(montant) autocomplete="off" data-tout=""; span { "€" } (ic("crayon")) }
        div.g { (champ("motif", "Motif", s.map_or(motif.as_deref().unwrap_or(""), |s| &s.motif), "text", false)) }
        p.foot { "Montant total pour la saison, licence comprise. Le motif est gardé au journal et dans la fiche, jamais sur la facture." }
        button.p.esp { "Enregistrer" }
        @if motif.is_some() { button.t type="button" hx-post={"/adherents/" (a.id) "/montant"} hx-vals=(json!({"montant": format!("{}.{:02}", normal / 100, normal % 100)}).to_string()) hx-target="#dlg" { "Revenir au tarif normal, " (euros(normal)) } }
    }))
}
pub async fn montant(State(st): State<Etat>, Path(id): Path<i64>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    Ok(vue_ajuster(&st, &un(&st.db, &c, id).await?, None, None).await?.into_response())
}
pub async fn ajuster(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>, h: HeaderMap, Form(s): Form<Ajustement>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let mut tx = st.db.begin().await?;
    sqlx::query("SELECT 1 FROM famille WHERE id = (SELECT famille_id FROM personne WHERE id = $1) FOR UPDATE").bind(id).execute(&mut *tx).await?;
    let a: Adherent = sqlx::query_as(&format!("{ADHERENT} WHERE p.id = $2 AND a.id IS NOT NULL")).bind(c.saison_id).bind(id).fetch_optional(&mut *tx).await?.ok_or(Erreur::Introuvable)?;
    let adh = a.adhesion_id.ok_or(Erreur::Introuvable)?;
    let (normal, ancien) = tarif_normal(&mut tx, adh).await?;
    let motif: String = s.motif.trim().chars().filter(|c| !c.is_control()).take(200).collect();
    let voulu = centimes(&s.montant).filter(|m| (0..=1_000_000).contains(m));
    let erreur = match voulu {
        _ if s.avant != a.du => Some("Le montant a changé entre-temps. Vérifiez, puis recommencez."),
        None => Some("Indiquez un montant, par exemple 200 ou 200,50."),
        Some(m) if m != normal && motif.is_empty() => Some("Indiquez un motif."),
        _ => None,
    };
    if let Some(e) = erreur {
        drop(tx);
        return Ok(a_corriger(vue_ajuster(&st, &a, (s.avant == a.du).then_some(&s), Some(e)).await?));
    }
    let voulu = voulu.unwrap_or(normal);
    let ecart = voulu - normal;
    if voulu != a.du || (ecart != 0 && ancien.as_deref() != Some(motif.as_str())) {
        let ligne = [("Ajustement".to_string(), ecart)];
        poser_lignes(&mut tx, adh, "ajustement", if ecart == 0 { &[] } else { &ligne }).await?;
        sqlx::query("UPDATE adhesion_ligne SET motif = $1 WHERE adhesion_id = $2 AND genre = 'ajustement'").bind(&motif).bind(adh).execute(&mut *tx).await?;
        let texte = if ecart == 0 { "retour au tarif normal".to_string() } else { format!("motif : {motif}") };
        journal::ecrire(&mut tx, Some(u.id), "ajustement", "personne", Some(id), json!({"cotisation": [a.du, voulu], "texte": texte})).await?;
        tx.commit().await?;
    }
    Ok(revenir(&h, &format!("/adherents/{id}?onglet=paiements"), "ajuste"))
}
pub async fn recalculer_un(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let mut tx = st.db.begin().await?;
    sqlx::query("SELECT 1 FROM famille WHERE id = (SELECT famille_id FROM personne WHERE id = $1) FOR UPDATE").bind(id).execute(&mut *tx).await?;
    let a: Option<Adherent> = sqlx::query_as(&format!("{ADHERENT} WHERE p.id = $2 AND a.id IS NOT NULL")).bind(c.saison_id).bind(id).fetch_optional(&mut *tx).await?;
    recalculer(&mut tx, &c, u.id, &a.ok_or(Erreur::Introuvable)?).await?;
    tx.commit().await?;
    Ok(aller(&format!("/adherents/{id}?onglet=paiements&m=recalcule")))
}
/// Montant affiché pendant l'inscription. Rien n'est enregistré.
pub async fn calcul(State(st): State<Etat>, Form(s): Form<Saisie>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let Ok(ne) = s.naissance.parse::<NaiveDate>() else {
        return Ok(html! { p.foot { "Indiquez la date de naissance pour voir le montant à régler." } }.into_response());
    };
    let fratrie: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM adhesion a JOIN personne p ON p.id = a.personne_id WHERE p.famille_id = $1 AND a.saison_id = $2 AND p.id IS DISTINCT FROM $3)")
        .bind(s.famille.parse::<i64>().ok()).bind(c.saison_id).bind(s.personne.parse::<i64>().ok()).fetch_one(&st.db).await?;
    let mut l = lignes_cotisation(&c.tarif, &c.situation(ne, &s.grade, fratrie, !s.pass_code.trim().is_empty()));
    l.extend(c.lignes_licence(ne, &s.federation, s.licence_offerte.is_some()));
    Ok(html! {
        h2 { "À régler" }
        div.g {
            @for (t, m) in &l { div.f { span { (t) } b.num.leger { (euros(*m)) } } }
            div.f { span { b { "Total" } } b.num { (euros(l.iter().map(|x| x.1).sum())) } }
        }
    }.into_response())
}
/// La famille est verrouillée par l'appelant : le rang dans la fratrie est sûr.
async fn inscrire(c: &mut PgConnection, cx: &Contexte, famille: i64, personne: i64, v: &Valide) -> sqlx::Result<(i64, i64)> {
    let autres: i64 = sqlx::query_scalar("SELECT count(*) FROM adhesion a JOIN personne p ON p.id = a.personne_id WHERE p.famille_id = $1 AND a.saison_id = $2 AND p.id <> $3")
        .bind(famille).bind(cx.saison_id).bind(personne).fetch_one(&mut *c).await?;
    let fratrie = autres > 0;
    let id: i64 = sqlx::query_scalar("INSERT INTO adhesion (personne_id, saison_id, lieu_id, fratrie, reglement, droit_image, pass_code, federation, licence_offerte, image_reseaux) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10) RETURNING id")
        .bind(personne).bind(cx.saison_id).bind(v.lieu).bind(fratrie).bind(v.s.reglement.is_some()).bind(v.s.droit_image.is_some()).bind(&v.s.pass_code)
        .bind(&v.s.federation).bind(v.s.licence_offerte.is_some()).bind(v.s.image_reseaux.is_some())
        .fetch_one(&mut *c).await?;
    let du = poser_lignes(c, id, "cotisation", &lignes_cotisation(&cx.tarif, &cx.situation(v.naissance, &v.s.grade, fratrie, !v.s.pass_code.is_empty()))).await?
        + poser_lignes(c, id, "licence", &cx.lignes_licence(v.naissance, &v.s.federation, v.s.licence_offerte.is_some())).await?;
    Ok((id, du))
}
async fn maj_famille(c: &mut PgConnection, id: i64, s: &Saisie) -> Result<(), Echec> {
    match sqlx::query("UPDATE famille SET responsable=$1, tel1=$2, tel2=$3, email=$4, adresse=$5, code_postal=$6, ville=$7, email2=$9 WHERE id=$8")
        .bind(&s.responsable).bind(&s.tel1).bind(&s.tel2).bind(&s.email).bind(&s.adresse).bind(&s.code_postal).bind(&s.ville).bind(id).bind(&s.email2)
        .execute(c).await
    {
        Ok(_) => Ok(()),
        Err(e) if doublon(&e) => refus("Une autre famille utilise déjà cette adresse e-mail."),
        Err(e) => Err(e.into()),
    }
}

#[derive(Deserialize)]
pub struct Dans {
    famille: Option<i64>,
}
fn vue_nouveau(s: &Saisie, c: &Contexte, e: Option<&str>) -> Markup {
    feuille("Nouvel adhérent", Some("/adherents/nouveau"), e, html! { (champs(s, c, true)) button.p.esp { "Inscrire" } })
}
pub async fn nouveau(State(st): State<Etat>, Query(d): Query<Dans>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let mut s = Saisie::default();
    if let Some(f) = d.famille {
        let a: Adherent = sqlx::query_as(&format!("{ADHERENT} WHERE p.famille_id = $2 ORDER BY p.id LIMIT 1")).bind(c.saison_id).bind(f).fetch_optional(&st.db).await?.ok_or(Erreur::Introuvable)?;
        s = Saisie { version: String::new(), prenom: String::new(), naissance: String::new(), sexe: String::new(), grade: String::new(), tel: String::new(), pass_code: String::new(), reglement: None, droit_image: None, image_reseaux: None, ..Saisie::from(&a) };
    }
    s.personne.clear();
    s.licence_offerte = None;
    s.federation = c.federations.first().cloned().unwrap_or_default();
    if c.lieux.len() == 1 {
        s.lieu = c.lieux[0].0.to_string();
    }
    Ok(vue_nouveau(&s, &c, None).into_response())
}
pub async fn creer(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Form(s): Form<Saisie>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let v = match valider(s, &c) {
        Ok(v) => v,
        Err((s, e)) => return Ok(a_corriger(vue_nouveau(&s, &c, Some(&e)))),
    };
    match creer_dans(&st, &c, u.id, &v).await {
        Ok(id) => Ok(aller(&format!("/adherents/{id}?m=cree"))),
        Err(Echec::Refus(e)) => Ok(a_corriger(vue_nouveau(&v.s, &c, Some(&e)))),
        Err(Echec::Panne(e)) => Err(e),
    }
}
async fn creer_dans(st: &Etat, c: &Contexte, auteur: i64, v: &Valide) -> Result<i64, Echec> {
    let mut tx = st.db.begin().await?;
    let id = creer_tx(&mut tx, c, auteur, v).await?;
    tx.commit().await?;
    Ok(id)
}
pub async fn creer_tx(tx: &mut PgConnection, c: &Contexte, auteur: i64, v: &Valide) -> Result<i64, Echec> {
    if v.s.reglement.is_none() {
        return refus("Le règlement intérieur doit être accepté.");
    }
    // Même nom et même date de naissance, accents et majuscules mis à part.
    let memes: Vec<(String, String)> = sqlx::query_as("SELECT prenom, nom FROM personne WHERE naissance = $1").bind(v.naissance).fetch_all(&mut *tx).await?;
    let nom = format!("{} {}", v.s.prenom, v.s.nom);
    if memes.iter().map(|(p, n)| format!("{p} {n}")).any(|x| trouve(&nom, &x) && trouve(&x, &nom)) {
        return refus(format!("{nom} existe déjà avec cette date de naissance. Cherchez sa fiche ou passez par Réinscriptions."));
    }
    let famille: i64 = match v.s.famille.parse::<i64>() {
        Ok(f) => {
            let f: Option<i64> = sqlx::query_scalar("SELECT id FROM famille WHERE id = $1 FOR UPDATE").bind(f).fetch_optional(&mut *tx).await?;
            let f = f.ok_or(Echec::Panne(Erreur::Introuvable))?;
            maj_famille(tx, f, &v.s).await?;
            f
        }
        Err(_) => {
            let r = sqlx::query_scalar("INSERT INTO famille (responsable, tel1, tel2, email, adresse, code_postal, ville, email2) VALUES ($1,$2,$3,$4,$5,$6,$7,$8) RETURNING id")
                .bind(&v.s.responsable).bind(&v.s.tel1).bind(&v.s.tel2).bind(&v.s.email).bind(&v.s.adresse).bind(&v.s.code_postal).bind(&v.s.ville).bind(&v.s.email2)
                .fetch_one(&mut *tx).await;
            match r {
                Ok(f) => f,
                Err(e) if doublon(&e) => return refus("Une famille utilise déjà cet e-mail. Ouvrez la fiche d'un de ses membres, puis « Ajouter un membre de la famille »."),
                Err(e) => return Err(e.into()),
            }
        }
    };
    let id: i64 = sqlx::query_scalar("INSERT INTO personne (famille_id, nom, prenom, naissance, sexe, grade, tel) VALUES ($1,$2,$3,$4,$5,$6,$7) RETURNING id")
        .bind(famille).bind(&v.s.nom).bind(&v.s.prenom).bind(v.naissance).bind(&v.s.sexe).bind(&v.s.grade).bind(&v.s.tel)
        .fetch_one(&mut *tx).await?;
    let (_, du) = inscrire(tx, c, famille, id, v).await?;
    journal::ecrire(tx, Some(auteur), "inscription", "personne", Some(id), json!({"nom": nom, "saison": c.saison, "cotisation": du})).await?;
    Ok(id)
}

fn vue_modifier(id: i64, s: &Saisie, c: &Contexte, famille: bool, e: Option<&str>) -> Markup {
    feuille("Modifier la fiche", Some(&format!("/adherents/{id}/modifier")), e, html! {
        (champs(s, c, false))
        @if famille { p.foot { "Le responsable et les coordonnées sont communs à toute la famille." } }
        button.p.esp { "Enregistrer" }
    })
}
async fn a_famille(st: &Etat, a: &Adherent) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT count(*) > 1 FROM personne WHERE famille_id = $1").bind(a.famille_id).fetch_one(&st.db).await
}
pub async fn modifier(State(st): State<Etat>, Path(id): Path<i64>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let a = un(&st.db, &c, id).await?;
    if a.adhesion_id.is_none() {
        return Ok(vue_reinscrire(id, &Saisie::from(&a).pour_reinscrire(), &c, None).into_response());
    }
    Ok(vue_modifier(id, &Saisie::from(&a), &c, a_famille(&st, &a).await?, None).into_response())
}
pub async fn enregistrer(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>, Form(s): Form<Saisie>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let a = un(&st.db, &c, id).await?;
    let fam = a_famille(&st, &a).await?;
    let v = match valider(s, &c) {
        Ok(v) => v,
        Err((s, e)) => return Ok(a_corriger(vue_modifier(id, &s, &c, fam, Some(&e)))),
    };
    match modifier_dans(&st, &c, u.id, id, &v).await {
        Ok(()) => Ok(aller(&format!("/adherents/{id}?m=modifie"))),
        Err(Echec::Refus(e)) => Ok(a_corriger(vue_modifier(id, &v.s, &c, fam, Some(&e)))),
        Err(Echec::Panne(e)) => Err(e),
    }
}

/// Verrouille la famille puis relit la fiche. Refuse si quelqu'un l'a changée depuis l'affichage.
async fn verrouiller(tx: &mut PgConnection, c: &Contexte, id: i64, version: &str) -> Result<Adherent, Echec> {
    sqlx::query("SELECT 1 FROM famille WHERE id = (SELECT famille_id FROM personne WHERE id = $1) FOR UPDATE").bind(id).execute(&mut *tx).await?;
    let a: Option<Adherent> = sqlx::query_as(&format!("{ADHERENT} WHERE p.id = $2")).bind(c.saison_id).bind(id).fetch_optional(&mut *tx).await?;
    let a = a.ok_or(Echec::Panne(Erreur::Introuvable))?;
    if a.version.to_string() != version {
        return refus("Quelqu'un a modifié cette fiche entre-temps. Fermez, rechargez la page, puis refaites votre changement.");
    }
    Ok(a)
}
async fn maj_personne(tx: &mut PgConnection, a: &Adherent, v: &Valide) -> Result<(), Echec> {
    maj_famille(tx, a.famille_id, &v.s).await?;
    sqlx::query("UPDATE personne SET nom=$1, prenom=$2, naissance=$3, sexe=$4, grade=$5, tel=$6 WHERE id=$7")
        .bind(&v.s.nom).bind(&v.s.prenom).bind(v.naissance).bind(&v.s.sexe).bind(&v.s.grade).bind(&v.s.tel).bind(a.id)
        .execute(&mut *tx).await?;
    // Les coordonnées sont communes : la fiche de chaque membre change de version.
    sqlx::query("UPDATE personne SET version = version + 1 WHERE famille_id = $1").bind(a.famille_id).execute(&mut *tx).await?;
    Ok(())
}
fn differences(avant: &Saisie, apres: &Saisie) -> Value {
    let mut m = Map::new();
    let oui = |b: &Option<String>| if b.is_some() { "oui" } else { "non" }.to_string();
    for (k, x, y) in [
        ("nom", avant.nom.clone(), apres.nom.clone()), ("prenom", avant.prenom.clone(), apres.prenom.clone()),
        ("naissance", avant.naissance.clone(), apres.naissance.clone()), ("sexe", avant.sexe.clone(), apres.sexe.clone()),
        ("grade", avant.grade.clone(), apres.grade.clone()), ("lieu", avant.lieu.clone(), apres.lieu.clone()),
        ("tel", avant.tel.clone(), apres.tel.clone()), ("responsable", avant.responsable.clone(), apres.responsable.clone()),
        ("tel1", avant.tel1.clone(), apres.tel1.clone()), ("tel2", avant.tel2.clone(), apres.tel2.clone()),
        ("email", avant.email.clone(), apres.email.clone()), ("email2", avant.email2.clone(), apres.email2.clone()), ("adresse", avant.adresse.clone(), apres.adresse.clone()),
        ("code_postal", avant.code_postal.clone(), apres.code_postal.clone()), ("ville", avant.ville.clone(), apres.ville.clone()),
        ("pass_code", avant.pass_code.clone(), apres.pass_code.clone()),
        ("licence", avant.federation.clone(), apres.federation.clone()), ("licence_offerte", oui(&avant.licence_offerte), oui(&apres.licence_offerte)),
        ("reglement", oui(&avant.reglement), oui(&apres.reglement)), ("droit_image", oui(&avant.droit_image), oui(&apres.droit_image)), ("image_reseaux", oui(&avant.image_reseaux), oui(&apres.image_reseaux)),
    ] {
        if x != y {
            m.insert(k.into(), json!([x, y]));
        }
    }
    Value::Object(m)
}
async fn modifier_dans(st: &Etat, c: &Contexte, auteur: i64, id: i64, v: &Valide) -> Result<(), Echec> {
    let mut tx = st.db.begin().await?;
    let a = verrouiller(&mut tx, c, id, &v.s.version).await?;
    let Some(adh) = a.adhesion_id else { return refus("Cette personne n'est pas inscrite cette saison.") };
    let mut d = differences(&Saisie::from(&a), &v.s);
    maj_personne(&mut tx, &a, v).await?;
    sqlx::query("UPDATE adhesion SET lieu_id=$1, reglement=$2, droit_image=$3, pass_code=$4, federation=$6, licence_offerte=$7, image_reseaux=$8 WHERE id=$5")
        .bind(v.lieu).bind(v.s.reglement.is_some()).bind(v.s.droit_image.is_some()).bind(&v.s.pass_code).bind(adh)
        .bind(&v.s.federation).bind(v.s.licence_offerte.is_some()).bind(v.s.image_reseaux.is_some()).execute(&mut *tx).await?;
    // La cotisation est figée, sauf si un critère de tarif de cette personne change.
    let f = a.fratrie == Some(true);
    let avant = c.situation(a.naissance, &a.grade, f, a.pass());
    let apres = c.situation(v.naissance, &v.s.grade, f, !v.s.pass_code.is_empty());
    if avant != apres {
        poser_lignes(&mut tx, adh, "cotisation", &lignes_cotisation(&c.tarif, &apres)).await?;
    }
    let avant = c.lignes_licence(a.naissance, a.federation.as_deref().unwrap_or(""), a.licence_offerte == Some(true));
    let apres = c.lignes_licence(v.naissance, &v.s.federation, v.s.licence_offerte.is_some());
    if avant != apres {
        poser_lignes(&mut tx, adh, "licence", &apres).await?;
    }
    let du = total(&mut tx, adh).await?;
    if du != a.du {
        d["cotisation"] = json!([a.du, du]);
    }
    journal::ecrire(&mut tx, Some(auteur), "modification", "personne", Some(id), d).await?;
    tx.commit().await?;
    Ok(())
}

impl Saisie {
    /// Ce qui doit être redonné chaque saison repart à vide.
    fn pour_reinscrire(mut self) -> Self {
        self.reglement = None;
        self.droit_image = None;
        self.image_reseaux = None;
        self.pass_code.clear();
        self.licence_offerte = None;
        self
    }
}
fn vue_reinscrire(id: i64, s: &Saisie, c: &Contexte, e: Option<&str>) -> Markup {
    feuille("Réinscription", Some(&format!("/adherents/{id}/reinscrire")), e, html! {
        p.msg { "Les informations connues sont reprises. Vérifiez-les, puis validez." }
        (champs(s, c, true))
        button.p.esp { "Réinscrire pour " (c.saison) }
    })
}
pub async fn reinscrire(State(st): State<Etat>, Path(id): Path<i64>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let a = un(&st.db, &c, id).await?;
    if a.adhesion_id.is_some() {
        return Ok(aller(&format!("/adherents/{id}")));
    }
    let mut s = Saisie::from(&a).pour_reinscrire();
    let dernier: Option<(i64, String)> = sqlx::query_as("SELECT a.lieu_id, a.federation FROM adhesion a JOIN saison s ON s.id = a.saison_id WHERE a.personne_id = $1 ORDER BY s.annee DESC LIMIT 1").bind(id).fetch_optional(&st.db).await?;
    if let Some((l, f)) = dernier {
        s.lieu = l.to_string();
        s.federation = f;
    }
    Ok(vue_reinscrire(id, &s, &c, None).into_response())
}
pub async fn enregistrer_reinscription(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>, Form(s): Form<Saisie>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let v = match valider(s, &c) {
        Ok(v) => v,
        Err((s, e)) => return Ok(a_corriger(vue_reinscrire(id, &s, &c, Some(&e)))),
    };
    match reinscrire_dans(&st, &c, u.id, id, &v).await {
        Ok(()) => Ok(aller(&format!("/adherents/{id}?m=reinscrit"))),
        Err(Echec::Refus(e)) => Ok(a_corriger(vue_reinscrire(id, &v.s, &c, Some(&e)))),
        Err(Echec::Panne(e)) => Err(e),
    }
}
async fn reinscrire_dans(st: &Etat, c: &Contexte, auteur: i64, id: i64, v: &Valide) -> Result<(), Echec> {
    let mut tx = st.db.begin().await?;
    reinscrire_tx(&mut tx, c, auteur, id, v).await?;
    tx.commit().await?;
    Ok(())
}
pub async fn reinscrire_tx(tx: &mut PgConnection, c: &Contexte, auteur: i64, id: i64, v: &Valide) -> Result<(), Echec> {
    if v.s.reglement.is_none() {
        return refus("Le règlement intérieur doit être accepté.");
    }
    let a = verrouiller(tx, c, id, &v.s.version).await?;
    if a.adhesion_id.is_some() {
        return refus("Cette personne est déjà inscrite pour la saison en cours.");
    }
    maj_personne(tx, &a, v).await?;
    let (_, du) = inscrire(tx, c, a.famille_id, id, v).await?;
    journal::ecrire(tx, Some(auteur), "reinscription", "personne", Some(id), json!({"saison": c.saison, "cotisation": du})).await?;
    Ok(())
}

pub async fn reinscriptions(State(st): State<Etat>, Extension(u): Extension<Utilisateur>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let mut l: Vec<Adherent> = sqlx::query_as(&format!("{ADHERENT} WHERE a.id IS NULL")).bind(c.saison_id).fetch_all(&st.db).await?;
    l.sort_by_key(|a| a.cle());
    let cadre = Cadre::charger(&st, &u, "reinscriptions", None).await?;
    Ok(cadre.page("Réinscriptions", html! {
        h1 { "Réinscriptions" }
        p.sub { (l.len()) " personne" @if l.len() > 1 { "s" } " déjà connue" @if l.len() > 1 { "s" } ", pas encore inscrite" @if l.len() > 1 { "s" } " pour " (c.saison) }
        label.s.esp { (ic("chercher")) input type="search" data-chercher="#gens" placeholder="Nom ou prénom" aria-label="Rechercher" autocomplete="off"; }
        div.g.esp #gens {
            @for a in &l { button.r hx-get={"/adherents/" (a.id) "/reinscrire"} hx-target="#dlg" data-texte={(a.cle()) " " (a.cle())} { (initiales(&a.prenom, &a.nom)) div { strong { (a.prenom) " " (a.nom) } small { (age(auj(), a.naissance)) " ans" @if !a.responsable.is_empty() { ", " (a.responsable) } } } span.t { "Réinscrire" } } }
            p.empty hidden[!l.is_empty()] { "Personne à réinscrire" }
        }
    }).into_response())
}

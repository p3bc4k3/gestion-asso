use axum::extract::{Extension, Query, State};
use axum::response::IntoResponse;
use axum_extra::extract::Form;
use chrono::{DateTime, Local, Utc};
use maud::{Markup, html};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::adherents::{ADHERENT, Adherent, Categorie, Contexte, auj};
use super::factures::Presentation;
use super::presences::planning;
use super::saisie::recalculer;
use crate::courrier::Courrier;
use crate::droits::Utilisateur;
use crate::erreurs::Resultat;
use crate::metier::{JOURS, centimes, euros};
use crate::vues::{Cadre, Msg, a_corriger, aller, champ, coche, feuille, ic};
use crate::{Etat, journal};

fn bloc_tarifs(c: &Contexte, url: &str) -> Markup {
    let pour = |v: Vec<String>| if v.is_empty() { "Personne pour l'instant".to_string() } else { format!("Pour : {}", v.join(", ")) };
    let offertes: Vec<String> = c.categories.iter().filter(|k| k.licence_offerte).map(|k| k.nom.clone()).collect();
    let reduits: Vec<String> = c.categories.iter().filter(|k| k.tarif_reduit).map(|k| k.nom.clone()).chain(c.grades_reduits.iter().map(|g| format!("ceinture {}", g.to_lowercase()))).collect();
    let l = |t: &str, m: i64| html! { div.r { div { (t) } span.num { (euros(m)) } } };
    html! { div.g {
        (l("Cotisation", c.tarif.base))
        @for f in c.licences() { @let p = c.prix.get(&f).copied().unwrap_or(0); div.r { div { @if f != "Licence" { "Licence " } (f) @if p > 0 { br; small { "Cotisation + licence : " (euros(c.tarif.base + p)) } } } span.num { @if p > 0 { (euros(p)) } @else { span.sub { "Comprise" } } } } }
        @if c.prix.values().any(|p| *p > 0) { div.r { div { "Licence offerte" br; small { (pour(offertes)) } } } }
        div.r { div { "Tarif réduit" br; small { (pour(reduits)) } } span.num { (euros(c.tarif.reduit)) } }
        div.r { div { "Remise fratrie" br; small { (if c.tarif.cumul_fratrie { "Cumulable" } else { "Non cumulable" }) } } span.num { (euros(c.tarif.fratrie)) } }
        (l("Pass'Sport", c.tarif.pass)) (l("Montant minimum", c.tarif.plancher))
        button.r.t hx-get=(url) hx-target="#dlg" { "Modifier les tarifs" }
    } }
}
async fn suivante(c: &mut sqlx::PgConnection, annee: i32) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar("SELECT id FROM saison WHERE annee = $1").bind(annee).fetch_optional(c).await
}
/// Crée la saison suivante avec les tarifs de celle en cours, si elle n'a pas déjà été préparée.
pub async fn creer_suivante(c: &mut sqlx::PgConnection, actuelle: i64, annee: i32) -> sqlx::Result<i64> {
    sqlx::query("INSERT INTO saison (libelle, annee, base, reduit, fratrie, pass, plancher, cumul_fratrie, prix_licences, cat_reduites, cat_offertes, grades_reduits)
        SELECT $1, $2, base, reduit, fratrie, pass, plancher, cumul_fratrie, prix_licences, cat_reduites, cat_offertes, grades_reduits FROM saison WHERE id = $3 ON CONFLICT (annee) DO NOTHING")
        .bind(format!("{annee}-{}", annee + 1)).bind(annee).bind(actuelle).execute(&mut *c).await?;
    sqlx::query_scalar("SELECT id FROM saison WHERE annee = $1").bind(annee).fetch_one(c).await
}

/// Libellé, état, et vrai si tout va bien.
async fn etat_sauvegardes(st: &Etat) -> sqlx::Result<Vec<(&'static str, String, bool)>> {
    let (locale, distante, prevue): (Option<DateTime<Utc>>, Option<DateTime<Utc>>, Option<bool>) = sqlx::query_as(
        "SELECT (SELECT max(le) FROM sauvegarde WHERE locale), (SELECT max(le) FROM sauvegarde WHERE distante), (SELECT distante IS NOT NULL FROM sauvegarde ORDER BY id DESC LIMIT 1)").fetch_one(&st.db).await?;
    let dire = |d: Option<DateTime<Utc>>| match d {
        None => ("Aucune pour l'instant".to_string(), false),
        Some(d) => (d.with_timezone(&Local).format("%d/%m/%Y à %H:%M").to_string(), Utc::now() - d < chrono::Duration::hours(36)),
    };
    let (l, d) = (dire(locale), dire(distante));
    Ok(vec![("Sur cette machine", l.0, l.1), if prevue == Some(true) || distante.is_some() { ("Copie sur le NAS", d.0, d.1) } else { ("Copie sur le NAS", "Pas configurée".into(), false) }])
}
/// Pour l'accueil : ce qui ne va pas, ou rien.
pub async fn alerte_sauvegardes(st: &Etat) -> sqlx::Result<Option<String>> {
    // Installation toute récente : laisser le temps à la première copie.
    let recente: bool = sqlx::query_scalar("SELECT coalesce(min(cree_le) > now() - interval '1 day', true) FROM utilisateur").fetch_one(&st.db).await?;
    if recente || !st.cookie_sur {
        return Ok(None);
    }
    Ok(etat_sauvegardes(st).await?.into_iter().find(|x| !x.2).map(|x| format!("Sauvegarde à vérifier. {} : {}.", x.0, x.1.to_lowercase())))
}
pub async fn voir(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Query(q): Query<Msg>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let cadre = Cadre::charger(&st, &u, "reglages", q.m).await?;
    let sauvegardes = etat_sauvegardes(&st).await?;
    let cours = planning(&st.db).await?;
    let prochaine = match suivante(&mut *st.db.acquire().await?, c.annee + 1).await? {
        Some(id) => Some(Contexte::lire(&mut *st.db.acquire().await?, Some(id)).await?),
        None => None,
    };
    let (nom, adresse): (String, String) = sqlx::query_as("SELECT nom, adresse FROM reglages").fetch_one(&st.db).await?;
    Ok(cadre.page("Réglages", html! {
        h1 { "Réglages" }
        h2 { "Tarifs " (c.saison) }
        (bloc_tarifs(&c, "/reglages/tarifs"))
        p.foot { "Un changement s'applique aux prochaines inscriptions, pas à celles déjà enregistrées." }
        @if let Some(p) = &prochaine {
            h2 { "Tarifs " (p.saison) ", prochaine saison" }
            (bloc_tarifs(p, "/reglages/tarifs?saison=prochaine"))
            p.foot { "Ils s'appliqueront quand vous ouvrirez la saison. Rien ne change d'ici là." }
        } @else {
            div.g.esp { button.r hx-get="/reglages/tarifs?saison=prochaine" hx-target="#dlg" { div { strong { "Préparer les tarifs " (c.annee + 1) "-" (c.annee + 2) } small { "Sans rien changer à la saison en cours" } } (ic("suite")) } }
        }
        h2 { "Factures" }
        div.g {
            div.r { div { (nom) br; small.att[adresse.is_empty()] { (if adresse.is_empty() { "Adresse à compléter avant la première facture" } else { &adresse }) } } }
            button.r.t hx-get="/reglages/association" hx-target="#dlg" { "Modifier les coordonnées et mentions" }
            button.r.t hx-get="/reglages/facture" hx-target="#dlg" { "Logo, couleurs et numérotation" }
        }
        h2 { "E-mails" }
        div.g { button.r hx-get="/reglages/courriel" hx-target="#dlg" { div { "Envoi des factures et rappels" br; small { (match &*st.courrier { Courrier::Essai(None) => "Essai : aucun e-mail ne part".to_string(), Courrier::Essai(Some(s)) => format!("Essai, configuré avec {}", s.adresse), Courrier::Absent => "Pas encore configuré".into(), Courrier::Smtp(s) => format!("Depuis {}", s.adresse) }) } } (ic("suite")) } }
        h2 { "Sauvegardes" }
        div.g { @for (t, d, ok) in &sauvegardes { div.r { div { (t) } @if *ok { span.ok { (d) } } @else { span.att { (d) } } } } }
        h2 { "Planning des cours" }
        div.g {
            @for k in &cours { button.r hx-get={"/reglages/creneau?id=" (k.id)} hx-target="#dlg" { div { strong.an[!k.actif] { (JOURS[k.jour as usize - 1]) ", " (k.horaire()) } small { (k.titre()) ", " (k.lieu) @if !k.actif { ", retiré du planning" } } } (ic("suite")) } }
            button.r.t hx-get="/reglages/creneau" hx-target="#dlg" { "Ajouter un cours" }
        }
        h2 { "Lieux" }
        div.g { @for (_, n) in &c.lieux { div.r { div { (n) } } } button.r.t hx-get="/reglages/lieu" hx-target="#dlg" { "Ajouter un lieu" } }
        h2 { "Catégories" }
        div.g { @for k in &c.categories { div.r { div { (k.nom) br; small { (k.cours) } } span.sub { (k.age_min) @if k.age_max < 100 { " à " (k.age_max) } @else { " et +" } " ans" } } } }
        h2 { "Saison" }
        div.g { div.r { div { "En cours" } span { (c.saison) } } button.r.t hx-get="/reglages/saison" hx-target="#dlg" { "Ouvrir la saison suivante" } }
    }).into_response())
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Tarifs {
    saison: String,
    base: String,
    reduit: String,
    fratrie: String,
    pass: String,
    plancher: String,
    cumul: Option<String>,
    fed: Vec<String>,
    prix: Vec<String>,
    reduit_cat: Vec<i64>,
    reduit_grade: Vec<String>,
    offerte_cat: Vec<i64>,
    appliquer: Option<String>,
}
fn montant(c: i64) -> String {
    let c = c.abs();
    if c % 100 == 0 { (c / 100).to_string() } else { format!("{},{:02}", c / 100, c % 100) }
}
fn ages(k: &Categorie) -> String {
    if k.age_max < 100 { format!("{} à {} ans", k.age_min, k.age_max) } else { format!("{} ans et plus", k.age_min) }
}
fn vue_tarifs(t: &Tarifs, c: &Contexte, e: Option<&str>) -> Markup {
    let basculer = |nom: &str, valeur: &str, libelle: &str, detail: &str, oui: bool| html! { label.f { span { (libelle) @if !detail.is_empty() { br; small { (detail) } } } input type="checkbox" name=(nom) value=(valeur) checked[oui]; } };
    let prochaine = t.saison == "prochaine";
    feuille(&format!("Tarifs {}", c.saison), Some("/reglages/tarifs"), e, html! {
        input type="hidden" name="saison" value=(t.saison);
        h2 { "Cotisation" }
        div.g { (champ("base", "Cotisation (€)", &t.base, "text", true)) (champ("plancher", "Montant minimum (€)", &t.plancher, "text", true)) }
        h2 { "Licences, en plus de la cotisation" }
        div.g { @for (f, p) in t.fed.iter().zip(&t.prix) { label.f { span { (f) " (€)" input type="hidden" name="fed" value=(f); } input name="prix" value=(p) inputmode="decimal" required autocomplete="off"; } } }
        p.foot { "Laissez 0 si la licence est déjà comprise dans la cotisation." }
        h2 { "Licence offerte pour" }
        div.g { @for k in &c.categories { (basculer("offerte_cat", &k.id.to_string(), &k.nom, &ages(k), t.offerte_cat.contains(&k.id))) } }
        p.foot { "Pour une seule personne (bénévole, professeur…), cochez « Licence offerte » dans sa fiche." }
        h2 { "Tarif réduit" }
        div.g { (champ("reduit", "Réduction (€)", &t.reduit, "text", true)) }
        h2 { "Tarif réduit pour" }
        div.g {
            @for k in &c.categories { (basculer("reduit_cat", &k.id.to_string(), &k.nom, &format!("{}, {}", ages(k), k.cours), t.reduit_cat.contains(&k.id))) }
            @for g in &c.grades { (basculer("reduit_grade", g, &format!("Ceinture {}", g.to_lowercase()), "", t.reduit_grade.contains(g))) }
        }
        h2 { "Autres réductions" }
        div.g { (champ("fratrie", "Fratrie : moins (€)", &t.fratrie, "text", true)) (coche("cumul", "Fratrie cumulable", t.cumul.is_some(), false)) (champ("pass", "Pass'Sport : moins (€)", &t.pass, "text", true)) }
        p.foot { "La remise fratrie s'applique à partir du deuxième inscrit de la famille." }
        @if prochaine { p.msg { "Ces tarifs s'appliqueront à l'ouverture de la saison " (c.saison) "." } } @else {
        h2 { "Déjà inscrits en " (c.saison) }
        div.g { (coche("appliquer", "Recalculer leur montant", t.appliquer.is_some(), false)) }
        p.foot { "Sans cocher, seules les prochaines inscriptions changent. Les paiements reçus ne bougent jamais." }
        }
        button.p.esp { "Enregistrer" }
    })
}
/// Saison visée par le formulaire. La suivante, si elle n'existe pas encore, reprend les tarifs actuels.
async fn visee(st: &Etat, saison: &str) -> sqlx::Result<Contexte> {
    let mut c = Contexte::charger(&st.db).await?;
    if saison == "prochaine" {
        let annee = c.annee + 1;
        let mut db = st.db.acquire().await?;
        if let Some(id) = suivante(&mut db, annee).await? {
            return Contexte::lire(&mut db, Some(id)).await;
        }
        c.annee = annee;
        c.saison = format!("{annee}-{}", annee + 1);
    }
    Ok(c)
}
#[derive(Deserialize)]
pub struct Visee {
    #[serde(default)]
    saison: String,
}
pub async fn tarifs(State(st): State<Etat>, Query(v): Query<Visee>) -> Resultat {
    let c = visee(&st, &v.saison).await?;
    let t = &c.tarif;
    let fed = c.licences();
    let f = Tarifs {
        saison: v.saison,
        base: montant(t.base), reduit: montant(t.reduit), fratrie: montant(t.fratrie), pass: montant(t.pass), plancher: montant(t.plancher),
        cumul: t.cumul_fratrie.then(|| "1".into()),
        prix: fed.iter().map(|f| montant(c.prix.get(f).copied().unwrap_or(0))).collect(),
        fed,
        reduit_cat: c.categories.iter().filter(|k| k.tarif_reduit).map(|k| k.id).collect(),
        reduit_grade: c.grades_reduits.clone(),
        offerte_cat: c.categories.iter().filter(|k| k.licence_offerte).map(|k| k.id).collect(),
        appliquer: None,
    };
    Ok(vue_tarifs(&f, &c, None).into_response())
}
/// Tout ce qui fixe un montant, pour comparer avant et après dans le journal.
fn photo(c: &Contexte) -> Value {
    let noms = |f: &dyn Fn(&Categorie) -> bool| c.categories.iter().filter(|k| f(k)).map(|k| k.nom.as_str()).collect::<Vec<_>>().join(", ");
    let mut v = json!({
        "cotisation de base": euros(c.tarif.base), "réduction": euros(c.tarif.reduit), "fratrie": euros(c.tarif.fratrie), "Pass'Sport": euros(c.tarif.pass), "minimum": euros(c.tarif.plancher),
        "fratrie cumulable": if c.tarif.cumul_fratrie { "oui" } else { "non" },
        "tarif réduit pour": noms(&|k| k.tarif_reduit), "ceintures au tarif réduit": c.grades_reduits.join(", "), "licence offerte pour": noms(&|k| k.licence_offerte),
    });
    for f in c.licences() {
        v[format!("licence {f}")] = json!(euros(c.prix.get(&f).copied().unwrap_or(0)));
    }
    v
}
pub async fn enregistrer_tarifs(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Form(t): Form<Tarifs>) -> Resultat {
    let prochaine = t.saison == "prochaine";
    let c = visee(&st, &t.saison).await?;
    let montants: Option<Vec<i64>> = [&t.base, &t.reduit, &t.fratrie, &t.pass, &t.plancher].into_iter().chain(&t.prix).map(|x| centimes(x)).collect();
    let Some(v) = montants else { return Ok(a_corriger(vue_tarifs(&t, &c, Some("Vérifiez les montants : des chiffres, avec deux décimales au plus.")))) };
    let mut prix = c.prix.clone();
    prix.extend(t.fed.iter().cloned().zip(v[5..].iter().copied()).filter(|(f, _)| c.licences().contains(f)));
    let grades: Vec<&String> = c.grades.iter().filter(|g| t.reduit_grade.contains(g)).collect();
    let mut tx = st.db.begin().await?;
    // Le verrou sur les réglages évite de croiser l'ouverture de la saison.
    let (active, annee): (i64, i32) = sqlx::query_as("SELECT s.id, s.annee FROM reglages r JOIN saison s ON s.id = r.saison_id FOR UPDATE OF r").fetch_one(&mut *tx).await?;
    if c.annee != annee + prochaine as i32 {
        return Ok(a_corriger(vue_tarifs(&t, &c, Some("La saison en cours vient de changer. Fermez et recommencez."))));
    }
    let id = if prochaine { creer_suivante(&mut tx, active, annee + 1).await? } else { active };
    sqlx::query("UPDATE saison SET base=$1, reduit=$2, fratrie=$3, pass=$4, plancher=$5, cumul_fratrie=$6, prix_licences=$7, cat_reduites=$9, cat_offertes=$10, grades_reduits=$11 WHERE id=$8")
        .bind(v[0]).bind(-v[1]).bind(-v[2]).bind(-v[3]).bind(v[4]).bind(t.cumul.is_some()).bind(json!(prix)).bind(id)
        .bind(&t.reduit_cat).bind(&t.offerte_cat).bind(grades).execute(&mut *tx).await?;
    let n = Contexte::lire(&mut tx, Some(id)).await?;
    journal::ecrire(&mut tx, Some(u.id), "tarifs", "saison", Some(id), json!({"texte": format!("saison {}", n.saison), "avant": photo(&c), "apres": photo(&n)})).await?;
    if t.appliquer.is_some() && !prochaine {
        // Toutes les familles, dans l'ordre, pour ne pas croiser un paiement en cours.
        sqlx::query("SELECT 1 FROM famille ORDER BY id FOR UPDATE").execute(&mut *tx).await?;
        let l: Vec<Adherent> = sqlx::query_as(&format!("{ADHERENT} WHERE a.id IS NOT NULL")).bind(n.saison_id).fetch_all(&mut *tx).await?;
        for a in &l {
            recalculer(&mut tx, &n, u.id, a).await?;
        }
    }
    tx.commit().await?;
    Ok(aller(if prochaine { "/reglages?m=prochaine" } else { "/reglages?m=tarifs" }))
}

#[derive(Deserialize, Serialize, Default, sqlx::FromRow)]
#[serde(default)]
pub struct Association {
    nom: String,
    adresse: String,
    identifiant: String,
    contact: String,
    #[serde(default)]
    telephone: String,
    mentions: String,
}
fn vue_association(a: &Association, e: Option<&str>) -> Markup {
    feuille("Association", Some("/reglages/association"), e, html! {
        div.g { (champ("nom", "Nom", &a.nom, "text", true)) (champ("identifiant", "SIRET ou RNA", &a.identifiant, "text", false)) (champ("telephone", "Téléphone", &a.telephone, "tel", false)) (champ("contact", "E-mail de contact", &a.contact, "text", false)) }
        h2 { "Adresse" }
        textarea.bas name="adresse" required maxlength="300" aria-label="Adresse" placeholder="Rue, puis code postal et ville à la ligne" { (a.adresse) }
        h2 { "Mentions en bas de facture" }
        textarea.bas name="mentions" maxlength="1000" aria-label="Mentions" placeholder="Régime de TVA, conditions de règlement…" { (a.mentions) }
        p.foot { "Faites valider ces mentions par votre trésorier ou votre comptable. Les factures déjà créées ne changent pas." }
        button.p.esp { "Enregistrer" }
    })
}
pub async fn association(State(st): State<Etat>) -> Resultat {
    let a: Association = sqlx::query_as("SELECT nom, adresse, identifiant, contact, telephone, mentions FROM reglages").fetch_one(&st.db).await?;
    Ok(vue_association(&a, None).into_response())
}
pub async fn enregistrer_association(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Form(a): Form<Association>) -> Resultat {
    let net = |s: &str, max: usize| s.trim().replace("\r\n", "\n").chars().filter(|c| !c.is_control() || *c == '\n').take(max).collect::<String>();
    let ligne = |s: &str, max: usize| net(s, max).replace('\n', " ");
    let a = Association { nom: ligne(&a.nom, 120), adresse: net(&a.adresse, 300), identifiant: ligne(&a.identifiant, 80), contact: ligne(&a.contact, 120), telephone: ligne(&a.telephone, 30), mentions: net(&a.mentions, 1000) };
    if a.nom.is_empty() || a.adresse.is_empty() {
        return Ok(a_corriger(vue_association(&a, Some("Indiquez le nom et l'adresse."))));
    }
    let mut tx = st.db.begin().await?;
    let avant: Association = sqlx::query_as("SELECT nom, adresse, identifiant, contact, telephone, mentions FROM reglages FOR UPDATE").fetch_one(&mut *tx).await?;
    sqlx::query("UPDATE reglages SET nom=$1, adresse=$2, identifiant=$3, contact=$4, mentions=$5, telephone=$6").bind(&a.nom).bind(&a.adresse).bind(&a.identifiant).bind(&a.contact).bind(&a.mentions).bind(&a.telephone).execute(&mut *tx).await?;
    journal::ecrire(&mut tx, Some(u.id), "modification", "association", None, json!({"avant": avant, "apres": a})).await?;
    tx.commit().await?;
    Ok(aller("/reglages?m=association"))
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Essai {
    a: String,
}
fn vue_test(st: &Etat, a: &str, e: Option<&str>) -> Markup {
    feuille("E-mails", Some("/reglages/courriel"), e, html! {
        @match &*st.courrier {
            Courrier::Essai(Some(s)) => {
                p.msg { "Essai : aucun rappel ni facture ne part. Vous pouvez seulement vérifier la configuration, avec un test envoyé à " b { (s.adresse) } "." }
                input type="hidden" name="a" value=(s.adresse);
                button.p.esp { "Envoyer le test" }
            }
            Courrier::Smtp(s) => {
                p.msg { "Les e-mails partent de " b { (s.adresse) } ". Les réponses vont à l'adresse de contact de l'association, si c'est un e-mail." }
                div.g { (champ("a", "Envoyer un test à", a, "email", true)) }
                button.p.esp { "Envoyer le test" }
            }
            _ => (super::rappels::avis(st))
        }
        p.foot { "Le serveur d'envoi et son mot de passe se règlent dans le fichier .env du serveur, jamais ici : ils ne se retrouvent ainsi ni dans la base, ni dans les sauvegardes." }
    })
}
pub async fn courriel(State(st): State<Etat>, Extension(u): Extension<Utilisateur>) -> Resultat {
    Ok(vue_test(&st, &u.email, None).into_response())
}
pub async fn tester_courriel(State(st): State<Etat>, Form(f): Form<Essai>) -> Resultat {
    let Some(a) = super::utilisateurs::email_valable(&f.a) else { return Ok(a_corriger(vue_test(&st, &f.a, Some("Cette adresse e-mail n'est pas valable.")))) };
    match crate::courrier::tester(&st, &a).await {
        Ok(()) => Ok(aller("/reglages?m=courriel")),
        Err(e) => Ok(a_corriger(vue_test(&st, &a, Some(&format!("Le test n'est pas parti : {e:#}"))))),
    }
}

#[derive(Deserialize)]
pub struct Lieu {
    nom: String,
}
fn vue_lieu(n: &str, e: Option<&str>) -> Markup {
    feuille("Nouveau lieu", Some("/reglages/lieu"), e, html! { div.g { (champ("nom", "Nom", n, "text", true)) } button.p.esp { "Ajouter" } })
}
pub async fn lieu() -> Markup {
    vue_lieu("", None)
}
pub async fn ajouter_lieu(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Form(l): Form<Lieu>) -> Resultat {
    let nom: String = l.nom.trim().chars().filter(|c| !c.is_control()).take(80).collect();
    if nom.is_empty() {
        return Ok(a_corriger(vue_lieu("", Some("Indiquez un nom."))));
    }
    let mut tx = st.db.begin().await?;
    let id: Option<i64> = sqlx::query_scalar("INSERT INTO lieu (nom) VALUES ($1) ON CONFLICT DO NOTHING RETURNING id").bind(&nom).fetch_optional(&mut *tx).await?;
    if id.is_none() {
        return Ok(a_corriger(vue_lieu(&nom, Some("Ce lieu existe déjà."))));
    }
    journal::ecrire(&mut tx, Some(u.id), "creation", "lieu", id, json!({"nom": nom})).await?;
    tx.commit().await?;
    Ok(aller("/reglages?m=lieu"))
}

pub async fn saison(State(st): State<Etat>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let s = c.annee + 1;
    let prete = suivante(&mut *st.db.acquire().await?, s).await?.is_some();
    Ok(feuille("Nouvelle saison", Some("/reglages/saison"), None, html! {
        input type="hidden" name="annee" value=(s);
        p.msg { "Vous allez ouvrir la saison " b { (s) "-" (s + 1) } "." }
        p.msg { "Tous les adhérents passeront dans « Réinscriptions ». Rien n'est effacé : l'ancienne saison reste dans les fiches. " (if prete { "Les tarifs que vous avez préparés s'appliqueront." } else { "Les tarifs sont recopiés et modifiables ensuite." }) }
        p.msg.att { "Il n'y a pas de bouton pour revenir en arrière." }
        button.p.esp { "Ouvrir la saison" }
    }).into_response())
}
#[derive(Deserialize)]
pub struct Ouverture {
    annee: i32,
}
pub async fn ouvrir_saison(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Form(o): Form<Ouverture>) -> Resultat {
    let mut tx = st.db.begin().await?;
    let (id, annee): (i64, i32) = sqlx::query_as("SELECT s.id, s.annee FROM reglages r JOIN saison s ON s.id = r.saison_id FOR UPDATE").fetch_one(&mut *tx).await?;
    // Double clic : la deuxième demande trouve la saison déjà ouverte et ne fait rien.
    if o.annee == annee + 1 {
        let n = creer_suivante(&mut tx, id, o.annee).await?;
        sqlx::query("UPDATE reglages SET saison_id = $1").bind(n).execute(&mut *tx).await?;
        journal::ecrire(&mut tx, Some(u.id), "ouverture", "saison", Some(n), json!({"annee": o.annee})).await?;
        tx.commit().await?;
    }
    Ok(aller("/reglages?m=saison"))
}

#[derive(sqlx::FromRow)]
struct Entree {
    le: DateTime<Utc>,
    auteur: Option<String>,
    action: String,
    objet: String,
    cible: Option<String>,
    details: Value,
}
#[derive(Deserialize, Default)]
pub struct Page {
    avant: Option<i64>,
}
pub async fn journal(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Query(p): Query<Page>) -> Resultat {
    const N: i64 = 50;
    let l: Vec<(i64, Entree)> = {
        #[derive(sqlx::FromRow)]
        struct Rangee {
            id: i64,
            #[sqlx(flatten)]
            e: Entree,
        }
        let l: Vec<Rangee> = sqlx::query_as("SELECT j.id, j.le, u.nom AS auteur, j.action, j.objet, j.details,
              CASE WHEN j.objet IN ('personne','sante','licences','documents') THEN (SELECT prenom || ' ' || nom FROM personne WHERE id = j.objet_id)
                   WHEN j.objet = 'paiement' THEN (SELECT string_agg(p.prenom || ' ' || p.nom, ', ') FROM affectation x JOIN adhesion a ON a.id = x.adhesion_id JOIN personne p ON p.id = a.personne_id WHERE x.reglement_id = j.objet_id)
                   WHEN j.objet = 'caution' THEN (SELECT p.prenom || ' ' || p.nom FROM caution x JOIN adhesion a ON a.id = x.adhesion_id JOIN personne p ON p.id = a.personne_id WHERE x.id = j.objet_id)
                   WHEN j.objet = 'facture' THEN (SELECT annee || '-' || lpad(rang::text, 4, '0') FROM facture WHERE id = j.objet_id)
                   WHEN j.objet = 'utilisateur' THEN (SELECT nom FROM utilisateur WHERE id = j.objet_id) END AS cible
              FROM journal j LEFT JOIN utilisateur u ON u.id = j.auteur_id WHERE ($1::bigint IS NULL OR j.id < $1) ORDER BY j.id DESC LIMIT $2")
            .bind(p.avant).bind(N).fetch_all(&st.db).await?;
        l.into_iter().map(|r| (r.id, r.e)).collect()
    };
    let cadre = Cadre::charger(&st, &u, "journal", None).await?;
    Ok(cadre.page("Journal", html! {
        h1 { "Journal" }
        p.sub { "Qui a fait quoi, et quand. Personne ne peut modifier cette liste." }
        div.g.esp { @for (_, e) in &l { div.r { div {
            strong { (libelle(&e.action, &e.objet)) @if let Some(c) = &e.cible { " : " (c) } }
            small { (e.le.with_timezone(&Local).format("%d/%m/%Y à %H:%M")) ", " (e.auteur.as_deref().unwrap_or("système")) }
            @if let Some(d) = resume(&e.details) { small.dj { (d) } }
        } } } }
        @if l.len() as i64 == N { a.t.esp href={"/journal?avant=" (l[l.len() - 1].0)} { "Voir plus ancien" (ic("suite")) } }
    }).into_response())
}
fn libelle(action: &str, objet: &str) -> String {
    let a = match action {
        "connexion" => return "Connexion".into(),
        "installation" => return "Installation du logiciel".into(),
        "inscription" => return "Inscription".into(),
        "acceptee" => return "Demande d'inscription acceptée".into(),
        "refusee" => return "Demande d'inscription refusée".into(),
        "reinscription" => return "Réinscription".into(),
        "mot_de_passe" => return "Mot de passe choisi".into(),
        "invitation" => return "Lien personnel créé".into(),
        "tarifs" => return "Tarifs modifiés".into(),
        "ouverture" => return "Nouvelle saison ouverte".into(),
        "paiement" => return "Paiement".into(),
        "annule" => return "Paiement annulé".into(),
        "rejete" => return "Chèque rejeté".into(),
        "depot" => return "Dépôt en banque".into(),
        "encaissement" => return "Chèques encaissés".into(),
        "ajustement" => return "Montant dû modifié".into(),
        "recalcul" => return "Montant recalculé".into(),
        "facture" => return "Facture créée".into(),
        "avoir" => return "Avoir créé".into(),
        "rappel" => return "Rappels envoyés".into(),
        "renvoi" => return "E-mail renvoyé".into(),
        "envoi" => return "Facture envoyée par e-mail".into(),
        "export" => return "Export".into(),
        "double_activee" => return "Double authentification activée".into(),
        "double_codes" => return "Nouveaux codes de secours".into(),
        "double_retiree" => return "Double authentification retirée".into(),
        "document_depose" => return "Certificat ou attestation déposé".into(),
        "lien_depot" => return "Lien de dépôt créé".into(),
        "creation" => "Création",
        "refus" => "Refus",
        "suppression" => "Suppression",
        "modification" => "Modification",
        "validation" => "Validation",
        "retrait" => "Validation retirée",
        "consultation" => "Consultation",
        a => a,
    };
    let o = match objet {
        "personne" => "fiche",
        "utilisateur" => "compte",
        "creneau" => "cours",
        "association" => "coordonnées de l'association",
        "sante" => "santé",
        "licences" => "licence",
        "documents" => "document médical",
        o => o,
    };
    format!("{a}, {o}")
}
/// Champs changés, sous la forme « ville : Lyon → Sète ».
fn resume(d: &Value) -> Option<String> {
    let t = |v: &Value| match v {
        Value::String(s) if s.is_empty() => "vide".into(),
        Value::String(s) => s.clone(),
        Value::Null => "vide".into(),
        v => v.to_string(),
    };
    let m = d.as_object()?;
    let mut l: Vec<String> = m
        .iter()
        .filter_map(|(k, v)| match v.as_array().map(Vec::as_slice) {
            Some([a, b]) if k == "cotisation" => Some(format!("cotisation : {} → {}", euros(a.as_i64()?), euros(b.as_i64()?))),
            Some([a, b]) => Some(format!("{k} : {} → {}", t(a), t(b))),
            _ => None,
        })
        .collect();
    if let (Some(a), Some(b)) = (m.get("avant"), m.get("apres")) {
        match (a.as_object(), b.as_object()) {
            (Some(a), Some(b)) => l.extend(b.iter().filter(|(k, v)| a.get(*k) != Some(v)).map(|(k, v)| format!("{k} : {} → {}", t(a.get(k).unwrap_or(&Value::Null)), t(v)))),
            _ => l.push(format!("{} → {}", t(a), t(b))),
        }
    }
    if let Some(t) = m.get("texte").and_then(Value::as_str) {
        l.insert(0, t.into());
    }
    (!l.is_empty()).then(|| l.join(" · "))
}

// ---- Présentation des factures ----
#[derive(Deserialize)]
pub struct Modele {
    nom: String,
    titre: String,
    accent: String,
    cotisation: String,
    dernier: String,
    /// Vide : inchangé. « retirer » : enlevé. Sinon l'image, préparée par le navigateur.
    #[serde(default)]
    logo: String,
    #[serde(default)]
    tampon: String,
}
async fn lire_modele(st: &Etat) -> sqlx::Result<(Presentation, i32)> {
    let (p, n): (sqlx::types::Json<Presentation>, i32) = sqlx::query_as("SELECT presentation, CASE WHEN facture_annee = $1 THEN facture_rang ELSE 0 END FROM reglages").bind(chrono::Datelike::year(&auj())).fetch_one(&st.db).await?;
    Ok((p.0, n))
}
fn vue_modele(p: &Presentation, dernier: &str, e: Option<&str>) -> Markup {
    let image = |nom: &str, titre: &str, id: Option<i64>| html! {
        div.f.img { span { (titre) } img data-apercu=(nom) src=[id.map(|i| format!("/image/{i}"))] alt="" hidden[id.is_none()];
            label.t { "Choisir" input type="file" id={"i-" (nom)} accept="image/*" data-image=(nom) aria-label={"Choisir : " (titre)}; } input type="hidden" name=(nom) data-valeur=(nom);
            button.t.ko type="button" data-retirer=(nom) hidden[id.is_none()] { "Retirer" } }
    };
    let couleur = |nom: &str, titre: &str, v: &str| html! { label.f { span { (titre) } input type="color" name=(nom) value=(v); } };
    feuille("Présentation des factures", Some("/reglages/facture"), e, html! {
        h2 { "Images" }
        div.g { (image("logo", "Logo", p.logo)) (image("tampon", "Tampon", p.tampon)) }
        h2 { "Couleurs" }
        div.g { (couleur("nom", "Nom de l'association", &p.nom)) (couleur("titre", "Bandeau, titre et tableau", &p.titre)) (couleur("accent", "Date et total", &p.accent)) }
        h2 { "Textes" }
        div.g { (champ("cotisation", "Nom de la cotisation", &p.cotisation, "text", true)) }
        h2 { "Numérotation" }
        div.g { (champ("dernier", &format!("Dernier numéro de {}", chrono::Datelike::year(&auj())), dernier, "number", true)) }
        p.foot { "Si vous avez déjà fait des factures cette année avec un autre outil, indiquez le dernier numéro utilisé : la suite continue après lui. Sinon, laissez 0." }
        button.p.esp { "Enregistrer" }
        p.foot { "Les factures déjà créées gardent leur présentation." }
    })
}
pub async fn modele(State(st): State<Etat>) -> Resultat {
    let (p, n) = lire_modele(&st).await?;
    Ok(vue_modele(&p, &n.to_string(), None).into_response())
}
pub async fn enregistrer_modele(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Form(m): Form<Modele>) -> Resultat {
    use base64::Engine;
    let couleur = |t: &str| t.len() == 7 && t.starts_with('#') && t[1..].chars().all(|c| c.is_ascii_hexdigit());
    let (avant, _) = lire_modele(&st).await?;
    let refuser = |e: &str| Ok(a_corriger(vue_modele(&avant, &m.dernier, Some(e))));
    let cotisation: String = m.cotisation.trim().chars().filter(|c| !c.is_control()).take(40).collect();
    if ![&m.nom, &m.titre, &m.accent].iter().all(|c| couleur(c)) || cotisation.is_empty() {
        return refuser("Indiquez trois couleurs et le nom de la cotisation.");
    }
    let Some(dernier) = m.dernier.trim().parse::<i32>().ok().filter(|n| (0..1_000_000).contains(n)) else { return refuser("Le dernier numéro doit être un nombre, 0 au minimum.") };
    let mut images = vec![];
    for (v, ancien) in [(&m.logo, avant.logo), (&m.tampon, avant.tampon)] {
        images.push(match v.as_str() {
            "" => (ancien, None),
            "retirer" => (None, None),
            v => {
                let o = v.strip_prefix("data:image/png;base64,").and_then(|b| base64::engine::general_purpose::STANDARD.decode(b).ok()).filter(|o| o.len() < 1_000_000 && crate::pdf::Image::lire(o).is_some());
                let Some(o) = o else { return refuser("Cette image ne peut pas être lue. Essayez un fichier PNG ou JPEG.") };
                (None, Some(o))
            }
        });
    }
    let mut tx = st.db.begin().await?;
    let mut ids = vec![];
    for (id, neuve) in images {
        ids.push(match neuve {
            Some(o) => Some(sqlx::query_scalar::<_, i64>("INSERT INTO image (png) VALUES ($1) RETURNING id").bind(o).fetch_one(&mut *tx).await?),
            None => id,
        });
    }
    let p = Presentation { nom: m.nom.clone(), titre: m.titre.clone(), accent: m.accent.clone(), cotisation, logo: ids[0], tampon: ids[1] };
    sqlx::query("UPDATE reglages SET presentation = $1, facture_annee = $2, facture_rang = $3").bind(sqlx::types::Json(&p)).bind(chrono::Datelike::year(&auj())).bind(dernier).execute(&mut *tx).await?;
    journal::ecrire(&mut tx, Some(u.id), "modification", "association", None, json!({"avant": avant, "apres": p, "dernier_numero": dernier})).await?;
    tx.commit().await?;
    Ok(aller("/reglages?m=association"))
}

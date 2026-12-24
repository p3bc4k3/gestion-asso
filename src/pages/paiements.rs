//! Paiements d'une famille : saisie, détail, annulation. Un paiement enregistré ne se modifie pas.
use axum::extract::{Extension, Path, Query, State};
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use axum_extra::extract::Form;
use chrono::{DateTime, Datelike, Local, Months, NaiveDate, Utc};
use maud::{Markup, html};
use serde::Deserialize;
use serde_json::json;

use super::adherents::{ADHERENT, Adherent, Contexte, auj, inscrits, un};
use crate::auth::jeton;
use crate::droits::{Action, Utilisateur};
use crate::erreurs::{Erreur, Resultat};
use crate::metier::{centimes, euros, mois, normaliser, partager, repartir};
use crate::vues::{Cadre, Msg, a_corriger, champ, choix, date, feuille, ic, revenir};
use crate::{Etat, journal};

pub const MODES: [(&str, &str); 4] = [("cheque", "Chèque"), ("especes", "Espèces"), ("virement", "Virement"), ("autre", "Autre")];
const CHEQUES_MAX: i64 = 10;

#[derive(Clone, sqlx::FromRow)]
pub struct Paiement {
    pub id: i64,
    pub famille_id: i64,
    pub mode: String,
    pub centimes: i64,
    pub le: NaiveDate,
    pub numero: String,
    pub banque: String,
    pub mois: Option<NaiveDate>,
    pub etat: String,
    pub remise_id: Option<i64>,
    pub remis_le: Option<NaiveDate>,
    pub motif: String,
    pub clos_le: Option<DateTime<Utc>>,
    pub clos_par: Option<String>,
    pub auteur: String,
    pub cree_le: DateTime<Utc>,
    pub pour: String,
}
pub const PAIEMENT: &str = "SELECT r.id, r.famille_id, r.mode, r.centimes, r.le, r.numero, r.banque, r.mois, r.etat, r.remise_id, m.le AS remis_le, r.motif, r.clos_le, k.nom AS clos_par, u.nom AS auteur, r.cree_le,
  coalesce((SELECT string_agg(p.prenom || ' ' || p.nom, ', ' ORDER BY p.naissance) FROM affectation x JOIN adhesion a ON a.id = x.adhesion_id JOIN personne p ON p.id = a.personne_id WHERE x.reglement_id = r.id), '') AS pour
  FROM reglement r JOIN utilisateur u ON u.id = r.auteur_id LEFT JOIN utilisateur k ON k.id = r.clos_par LEFT JOIN remise m ON m.id = r.remise_id";

impl Paiement {
    pub fn mode(&self) -> &'static str {
        MODES.iter().find(|m| m.0 == self.mode).map_or("Autre", |m| m.1)
    }
    pub fn compte(&self) -> bool {
        !matches!(self.etat.as_str(), "annule" | "rejete")
    }
    pub fn etat(&self) -> Markup {
        html! {
            @match (self.etat.as_str(), self.mois) {
                ("recu", Some(m)) => span.att { "À déposer en " (mois(m)) },
                ("remis", _) => span.sub { "Déposé" },
                ("encaisse", _) => span.ok { "Encaissé" },
                ("annule", _) => span.ko { "Annulé" },
                ("rejete", _) => span.ko { "Rejeté" },
                _ => span.ok { "Reçu" },
            }
        }
    }
}

/// En-tête commun : titre et trois parties, à recevoir, chèques, factures.
pub fn entete(u: &Utilisateur, ici: &str, bouton: Markup) -> Markup {
    html! {
        div.ttl { h1 { "Paiements" } (bouton) }
        @if u.peut(Action::ModifierAdherents) { div.seg role="group" aria-label="Paiements" { @for (h, k, t) in [("/paiements", "recevoir", "À recevoir"), ("/cheques", "cheques", "Chèques"), ("/factures", "factures", "Factures")] { a href=(h) aria-current=[(ici == k).then_some("true")] { (t) } } } }
    }
}
/// Une ligne par famille qui doit encore quelque chose : toucher la ligne ouvre l'encaissement.
pub async fn liste(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Query(q): Query<Msg>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let mut l = inscrits(&st.db, &c).await?;
    l.retain(|a| a.reste() > 0);
    l.sort_by_key(|a| (a.cle(), a.id));
    let mut g: Vec<Vec<&Adherent>> = vec![];
    for a in &l {
        match g.iter_mut().find(|x| x[0].famille_id == a.famille_id) {
            Some(x) => x.push(a),
            None => g.push(vec![a]),
        }
    }
    let derniers: Vec<Paiement> = sqlx::query_as(&format!("{PAIEMENT} WHERE r.saison_id = $1 ORDER BY r.id DESC LIMIT 10")).bind(c.saison_id).fetch_all(&st.db).await?;
    let modif = u.peut(Action::ModifierAdherents);
    let cadre = Cadre::charger(&st, &u, "paiements", q.m).await?;
    let ligne = |x: &[&Adherent]| {
        let mut noms: Vec<&str> = vec![];
        for a in x {
            if !noms.contains(&a.nom.as_str()) {
                noms.push(&a.nom);
            }
        }
        let prenoms: Vec<&str> = x.iter().map(|a| a.prenom.as_str()).collect();
        html! { div { strong { (noms.join(", ")) } small { (prenoms.join(", ")) } } span.num.att { (euros(x.iter().map(|a| a.reste()).sum())) } (ic("suite")) }
    };
    let texte = |x: &[&Adherent]| normaliser(&x.iter().map(|a| format!("{} {} {}", a.prenom, a.nom, a.responsable)).collect::<Vec<_>>().join(" "));
    Ok(cadre.page("Paiements", html! {
        (entete(&u, "recevoir", html! {}))
        div.due { div { span.sub { "Reste à recevoir" } span.num { (euros(l.iter().map(|a| a.reste()).sum())) } } @if modif && !l.is_empty() { a.t href="/rappels" { (ic("cloche")) "Envoyer des rappels" } } }
        label.s { (ic("chercher")) input type="search" data-chercher="#gens" placeholder="Qui paie ? Nom ou prénom" aria-label="Rechercher" autocomplete="off"; }
        div.g.esp #gens {
            @for x in &g {
                @if modif { button.r data-texte=(texte(x)) hx-get={"/adherents/" (x[0].id) "/paiement"} hx-target="#dlg" { (ligne(x)) } }
                @else { a.r data-texte=(texte(x)) href={"/adherents/" (x[0].id) "?onglet=paiements"} { (ligne(x)) } }
            }
            p.empty hidden[!g.is_empty()] { "Tout est réglé" }
        }
        @if modif && !g.is_empty() { p.foot { "Touchez une famille pour enregistrer son paiement. Celles qui ont tout réglé n'apparaissent pas." } }
        @if !derniers.is_empty() {
            h2 { "Derniers paiements" }
            div.g { @for p in &derniers { button.r hx-get={"/paiements/" (p.id)} hx-target="#dlg" { div { strong.an[!p.compte()] { (p.pour) } small { (p.mode()) ", le " (date(p.le)) @if !p.compte() { ", " (p.etat()) } } } span.num.an[!p.compte()] { (euros(p.centimes)) } (ic("suite")) } } }
        }
    }).into_response())
}

/// Onglet « Paiements » de la fiche.
pub async fn onglet(st: &Etat, c: &Contexte, a: &Adherent, modif: bool) -> sqlx::Result<Markup> {
    let lignes: Vec<(String, i64, String)> = sqlx::query_as("SELECT CASE WHEN motif = '' THEN libelle ELSE libelle || ' : ' || motif END, centimes, genre FROM adhesion_ligne WHERE adhesion_id = $1 ORDER BY genre = 'ajustement', genre, id").bind(a.adhesion_id).fetch_all(&st.db).await?;
    let l: Vec<Paiement> = sqlx::query_as(&format!("{PAIEMENT} WHERE r.saison_id = $1 AND r.id IN (SELECT reglement_id FROM affectation WHERE adhesion_id = $2) ORDER BY r.le DESC, r.mois, r.id"))
        .bind(c.saison_id).bind(a.adhesion_id).fetch_all(&st.db).await?;
    let parts: Vec<(i64, i64)> = sqlx::query_as("SELECT reglement_id, centimes FROM affectation WHERE adhesion_id = $1").bind(a.adhesion_id).fetch_all(&st.db).await?;
    let part = |id: i64| parts.iter().find(|p| p.0 == id).map_or(0, |p| p.1);
    let banque: i64 = l.iter().filter(|p| p.compte() && p.etat != "recu").map(|p| part(p.id)).sum();
    let somme = |g: &str| lignes.iter().filter(|x| x.2 == g).map(|x| x.1).sum::<i64>();
    let reste = a.reste();
    let cautions = super::cautions::bloc(st, a, modif).await?;
    let factures = super::factures::bloc(st, a, modif).await?;
    Ok(html! {
        @if a.adhesion_id.is_none() { div.g.esp { p.empty { "Pas d'inscription cette saison" } } }
        @else {
            div.due {
                div { span.sub { (if reste < 0 { "Trop-perçu" } else { "Reste à régler" }) } span.num.ok[reste == 0].att[reste != 0] { (euros(reste.abs())) } }
                @if modif && reste > 0 { button.p hx-get={"/adherents/" (a.id) "/paiement"} hx-target="#dlg" { "Enregistrer un paiement" } }
            }
            @if modif && (reste > 0 || a.doc_type.is_none()) { button.t hx-get={"/rappels/message?ids=" (a.famille_id) "&genre=" (if reste <= 0 { "certificat" } else if a.doc_type.is_none() { "deux" } else { "paiement" })} hx-target="#dlg" { (ic("cloche")) "Envoyer un rappel" } }
            h2 { "Paiements" }
            div.g {
                @for p in &l {
                    button.r hx-get={"/paiements/" (p.id)} hx-target="#dlg" {
                        div { strong.an[!p.compte()] { (p.mode()) @if !p.numero.is_empty() { " n° " (p.numero) } } small { "Le " (date(p.le)) @if part(p.id) != p.centimes { ", sur " (euros(p.centimes)) " pour la famille" } br; (p.etat()) } }
                        span.num.an[!p.compte()] { (euros(part(p.id))) } (ic("suite"))
                    }
                }
                @if l.is_empty() { p.empty { "Aucun paiement enregistré" } }
            }
            @if a.paye > 0 && a.paye != banque { p.foot { "Reçu : " (euros(a.paye)) ", dont " (euros(a.paye - banque)) " en chèques pas encore déposés." } }
            (factures)
            (cautions)
            div.g.esp { details { summary { "Détail du montant dû : " (euros(a.du)) }
                @for (t, m, _) in &lignes { div.r { div { (t) } span.num { (euros(*m)) } } }
                @if somme("ajustement") == 0 && lignes.iter().any(|x| x.2 == "licence") { div.r { div { "Cotisation + licence" br; small { (euros(somme("cotisation"))) " + " (euros(somme("licence"))) } } b.num { (euros(a.du)) } } }
                @else { div.r { div { strong { "Total" } } b.num { (euros(a.du)) } } }
            } }
            @if modif { button.t.esp hx-get={"/adherents/" (a.id) "/montant"} hx-target="#dlg" { (ic("crayon")) "Modifier le montant dû" } }
            @if modif { button.t hx-post={"/adherents/" (a.id) "/recalculer"} hx-target="#dlg" { "Recalculer avec les tarifs actuels" } }
        }
    })
}

#[derive(Clone, Deserialize, Default)]
#[serde(default)]
pub struct Saisie {
    envoi: String,
    mode: String,
    montant: String,
    nb: String,
    le: String,
    banque: String,
    ids: Vec<i64>,
    numero: Vec<String>,
    part: Vec<String>,
    mois: Vec<String>,
}
impl Saisie {
    fn nb(&self) -> i64 {
        self.nb.parse().unwrap_or(1).clamp(1, CHEQUES_MAX)
    }
}
fn saisi(m: i64) -> String {
    if m % 100 == 0 { (m / 100).to_string() } else { format!("{},{:02}", m / 100, m % 100) }
}
fn debut_mois() -> NaiveDate {
    auj().with_day(1).unwrap_or_else(auj)
}
/// Du mois dernier à un an et demi.
fn mois_possibles() -> Vec<NaiveDate> {
    let d = debut_mois() - Months::new(1);
    (0..20).map(|i| d + Months::new(i)).collect()
}
async fn famille(c: &mut sqlx::PgConnection, cx: &Contexte, famille: i64) -> sqlx::Result<Vec<Adherent>> {
    sqlx::query_as(&format!("{ADHERENT} WHERE p.famille_id = $2 AND a.id IS NOT NULL ORDER BY p.naissance")).bind(cx.saison_id).bind(famille).fetch_all(c).await
}
/// Montants et mois proposés pour chaque chèque.
fn proposer(s: &mut Saisie) {
    let n = s.nb();
    let m = centimes(&s.montant).unwrap_or(0);
    s.part = partager(m, n).into_iter().map(saisi).collect();
    let premier = s.mois.first().and_then(|x| x.parse().ok()).unwrap_or_else(debut_mois);
    s.mois = (0..n as u32).map(|i| (premier + Months::new(i)).to_string()).collect();
    s.numero.resize(n as usize, String::new());
}

fn vue(id: i64, l: &[Adherent], s: &Saisie, e: Option<&str>) -> Markup {
    let url = format!("/adherents/{id}/paiement");
    let ap = format!("{url}/apercu");
    let dus: Vec<&Adherent> = l.iter().filter(|a| a.reste() > 0).collect();
    let reste: i64 = dus.iter().filter(|a| s.ids.contains(&a.adhesion_id.unwrap_or(0))).map(|a| a.reste()).sum();
    let nb = s.nb();
    let nbs: Vec<(String, String)> = (1..=CHEQUES_MAX).map(|i| (i.to_string(), if i == 1 { "Un seul".into() } else { format!("{i} chèques") })).collect();
    let ms: Vec<(String, String)> = mois_possibles().into_iter().map(|m| (m.to_string(), mois(m))).collect();
    let vide = String::new();
    feuille("Nouveau paiement", Some(&url), e, html! {
        input type="hidden" name="envoi" value=(s.envoi);
        @if dus.len() > 1 {
            h2 { "Pour" }
            div.g { @for a in &dus { label.f { span { (a.prenom) " " (a.nom) br; small { "Reste " (euros(a.reste())) } }
                input type="checkbox" name="ids" id={"i" (a.id)} value=(a.adhesion_id.unwrap_or(0)) checked[s.ids.contains(&a.adhesion_id.unwrap_or(0))] hx-post=(ap) hx-trigger="change" hx-target="#dlg"; } } }
        } @else { @for a in &dus { input type="hidden" name="ids" value=(a.adhesion_id.unwrap_or(0)); p.msg { (a.prenom) " " (a.nom) } } }
        // Avec plusieurs chèques, le total est repartagé par le serveur. Sinon rien ne bouge pendant la saisie.
        @let partage = (s.mode == "cheque" && nb > 1).then_some(&ap);
        label.amt { span.cache { "Montant en euros" } input #montant name="montant" inputmode="decimal" required value=(s.montant) autocomplete="off" data-reste=(reste) aria-describedby="restera" hx-post=[partage] hx-trigger=[partage.map(|_| "change")] hx-target="#dlg"; span { "€" } (ic("crayon")) }
        p.foot.centre #restera { "Montant modifiable. Reste à régler : " (euros(reste)) }
        fieldset.seg { legend.cache { "Mode de paiement" } @for (k, t) in MODES { label { input type="radio" name="mode" id={"m-" (k)} value=(k) checked[s.mode == k] hx-post=(ap) hx-trigger="change" hx-target="#dlg"; span { (t) } } } }
        @if s.mode == "cheque" {
            div.g {
                label.f { span { "Nombre de chèques" } select #nb name="nb" hx-post=(ap) hx-trigger="change" hx-target="#dlg" { @for (v, t) in &nbs { option value=(v) selected[*v == nb.to_string()] { (t) } } } }
                @for i in 0..nb as usize {
                    div.f.chq {
                        @if nb > 1 { span.num { (i + 1) } input name="part" id={"p" (i)} inputmode="decimal" required value=(s.part.get(i).unwrap_or(&vide)) aria-label={"Montant du chèque " (i + 1)} autocomplete="off"; "€" } @else { span { "À déposer en" } }
                        select name="mois" id={"o" (i)} aria-label={"À déposer en, chèque " (i + 1)} { @for (v, t) in &ms { option value=(v) selected[Some(v) == s.mois.get(i)] { (t) } } }
                    }
                }
            }
            @if nb > 1 { p.foot { "Montant et mois de dépôt de chaque chèque." } }
        }
        // Rempli d'avance ou facultatif : replié pour ne pas gêner.
        details.plus.g.esp open[s.le != auj().to_string() || !s.banque.is_empty() || s.numero.iter().any(|n| !n.is_empty())] {
            summary { (if s.mode == "cheque" { "Date, banque et numéros" } else { "Date" }) }
            (champ("le", "Reçu le", &s.le, "date", true))
            @if s.mode == "cheque" {
                (champ("banque", "Banque", &s.banque, "text", false))
                @for i in 0..nb as usize { label.f { span { (if nb > 1 { format!("Numéro du chèque {}", i + 1) } else { "Numéro".into() }) } input name="numero" id={"n" (i)} value=(s.numero.get(i).unwrap_or(&vide)) placeholder="Facultatif" autocomplete="off"; } }
            }
        }
        button.p.esp #payer { "Enregistrer " (centimes(&s.montant).map(euros).unwrap_or_default()) }
        p.foot { "En cas d'erreur, un paiement s'annule avec un motif." }
        // Un prix convenu avec la famille : c'est le dû qui change, pas le versement.
        details.plus { summary { "Changer le montant dû" }
            div.g { @for a in &dus { button.r type="button" hx-get={"/adherents/" (a.id) "/montant"} hx-target="#dlg" { div { (a.prenom) " " (a.nom) } span.num { (euros(a.du)) } (ic("suite")) } } }
        }
    })
}

pub async fn nouveau(State(st): State<Etat>, Path(id): Path<i64>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let a = un(&st.db, &c, id).await?;
    let l = famille(&mut *st.db.acquire().await?, &c, a.famille_id).await?;
    let dus: Vec<&Adherent> = l.iter().filter(|a| a.reste() > 0).collect();
    if dus.is_empty() {
        return Ok(feuille("Paiement", None, None, html! { p.msg { "Tout est déjà réglé pour cette famille." } }).into_response());
    }
    let mut s = Saisie {
        envoi: jeton()[..32].into(),
        mode: "cheque".into(),
        le: auj().to_string(),
        ids: dus.iter().filter_map(|a| a.adhesion_id).collect(),
        montant: saisi(dus.iter().map(|a| a.reste()).sum()),
        ..Default::default()
    };
    proposer(&mut s);
    Ok(vue(id, &l, &s, None).into_response())
}
/// Redessine la feuille quand un choix change le reste du formulaire. N'enregistre rien.
pub async fn apercu(State(st): State<Etat>, Path(id): Path<i64>, h: HeaderMap, Form(mut s): Form<Saisie>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let a = un(&st.db, &c, id).await?;
    let l = famille(&mut *st.db.acquire().await?, &c, a.famille_id).await?;
    if h.get("hx-trigger-name").is_some_and(|n| n == "ids") {
        s.montant = saisi(l.iter().filter(|a| a.adhesion_id.is_some_and(|i| s.ids.contains(&i))).map(|a| a.reste().max(0)).sum());
    }
    proposer(&mut s);
    Ok(vue(id, &l, &s, None).into_response())
}

struct Ligne {
    centimes: i64,
    numero: String,
    mois: Option<NaiveDate>,
}
fn propre(s: &str, max: usize) -> String {
    s.trim().chars().filter(|c| !c.is_control()).take(max).collect()
}
fn lire(s: &Saisie) -> Result<(NaiveDate, Vec<Ligne>), String> {
    if !MODES.iter().any(|m| m.0 == s.mode) {
        return Err("Choisissez un mode de paiement.".into());
    }
    let montant = centimes(&s.montant).filter(|m| *m > 0).ok_or("Indiquez un montant, par exemple 60 ou 60,50.")?;
    let le = s.le.parse::<NaiveDate>().ok().filter(|d| *d <= auj() && *d >= auj() - Months::new(24)).ok_or("La date de réception n'est pas valable.")?;
    if s.mode != "cheque" {
        return Ok((le, vec![Ligne { centimes: montant, numero: String::new(), mois: None }]));
    }
    let n = s.nb() as usize;
    let possibles = mois_possibles();
    let mut l = vec![];
    for i in 0..n {
        let c = if n == 1 { montant } else { s.part.get(i).and_then(|p| centimes(p)).filter(|m| *m > 0).ok_or(format!("Le montant du chèque {} n'est pas valable.", i + 1))? };
        let mois = s.mois.get(i).and_then(|m| m.parse().ok()).filter(|m| possibles.contains(m)).ok_or("Choisissez le mois de dépôt de chaque chèque.")?;
        l.push(Ligne { centimes: c, numero: propre(s.numero.get(i).map_or("", |x| x), 30), mois: Some(mois) });
    }
    let total: i64 = l.iter().map(|x| x.centimes).sum();
    if total != montant {
        return Err(format!("Les chèques font {} au total, pour un montant de {}.", euros(total), euros(montant)));
    }
    Ok((le, l))
}
pub async fn enregistrer(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>, h: HeaderMap, Form(s): Form<Saisie>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let a = un(&st.db, &c, id).await?;
    let mut tx = st.db.begin().await?;
    // Le verrou évite que deux personnes encaissent le même reste.
    sqlx::query("SELECT 1 FROM famille WHERE id = $1 FOR UPDATE").bind(a.famille_id).execute(&mut *tx).await?;
    let l = famille(&mut tx, &c, a.famille_id).await?;
    let fini = || Ok(revenir(&h, &format!("/adherents/{id}?onglet=paiements"), "paye"));
    let deja: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM reglement WHERE envoi = $1)").bind(&s.envoi).fetch_one(&mut *tx).await?;
    if deja {
        return fini();
    }
    let refuser = |e: &str| Ok(a_corriger(vue(id, &l, &s, Some(e))));
    if s.envoi.len() != 32 {
        return refuser("Fermez cette fenêtre et recommencez.");
    }
    let (le, lignes) = match lire(&s) {
        Ok(x) => x,
        Err(e) => return refuser(&e),
    };
    let choisis: Vec<&Adherent> = l.iter().filter(|a| a.reste() > 0 && a.adhesion_id.is_some_and(|i| s.ids.contains(&i))).collect();
    let mut restes: Vec<i64> = choisis.iter().map(|a| a.reste()).collect();
    let (total, reste): (i64, i64) = (lignes.iter().map(|x| x.centimes).sum(), restes.iter().sum());
    if total > reste {
        return refuser(&format!("Il reste {} à régler. Le montant ne peut pas dépasser cette somme.", euros(reste)));
    }
    let banque = propre(&s.banque, 60);
    for (rang, x) in lignes.iter().enumerate() {
        let r: i64 = sqlx::query_scalar("INSERT INTO reglement (famille_id, saison_id, mode, centimes, le, numero, banque, mois, etat, auteur_id, envoi, rang) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12) RETURNING id")
            .bind(a.famille_id).bind(c.saison_id).bind(&s.mode).bind(x.centimes).bind(le).bind(&x.numero).bind(if x.mois.is_some() { &banque } else { "" }).bind(x.mois)
            .bind(if x.mois.is_some() { "recu" } else { "valide" }).bind(u.id).bind(&s.envoi).bind(rang as i32)
            .fetch_one(&mut *tx).await?;
        for (i, p) in repartir(x.centimes, &restes).into_iter().enumerate().filter(|p| p.1 > 0) {
            sqlx::query("INSERT INTO affectation (reglement_id, adhesion_id, centimes) VALUES ($1,$2,$3)").bind(r).bind(choisis[i].adhesion_id).bind(p).execute(&mut *tx).await?;
            restes[i] -= p;
        }
        let mode = MODES.iter().find(|m| m.0 == s.mode).map_or("", |m| m.1);
        journal::ecrire(&mut tx, Some(u.id), "paiement", "paiement", Some(r), json!({"texte": format!("{mode} de {}", euros(x.centimes)), "centimes": x.centimes, "mode": s.mode})).await?;
    }
    tx.commit().await?;
    fini()
}

async fn lire_un(st: &Etat, id: i64) -> Resultat<Paiement> {
    sqlx::query_as(&format!("{PAIEMENT} WHERE r.id = $1")).bind(id).fetch_optional(&st.db).await?.ok_or(Erreur::Introuvable)
}
async fn vue_detail(st: &Etat, u: &Utilisateur, p: &Paiement, e: Option<&str>) -> Resultat<Markup> {
    let parts: Vec<(String, i64)> = sqlx::query_as("SELECT p.prenom || ' ' || p.nom, x.centimes FROM affectation x JOIN adhesion a ON a.id = x.adhesion_id JOIN personne p ON p.id = a.personne_id WHERE x.reglement_id = $1 ORDER BY p.naissance").bind(p.id).fetch_all(&st.db).await?;
    let quand = |d: DateTime<Utc>| d.with_timezone(&Local).format("%d/%m/%Y à %H:%M").to_string();
    let modif = u.peut(Action::ModifierAdherents);
    let annulable = modif && matches!(p.etat.as_str(), "valide" | "recu");
    let rejetable = u.peut(Action::Banque) && matches!(p.etat.as_str(), "remis" | "encaisse");
    let ms: Vec<(String, String)> = {
        let mut m = mois_possibles();
        if let Some(x) = p.mois.filter(|x| !m.contains(x)) {
            m.insert(0, x);
        }
        m.into_iter().map(|m| (m.to_string(), mois(m))).collect()
    };
    let ligne = |k: &str, v: Markup| html! { div.f { span { (k) } b.leger { (v) } } };
    Ok(feuille(p.mode(), None, e, html! {
        div.big.centre { span.num.an[!p.compte()] { (euros(p.centimes)) } (p.etat()) }
        div.g {
            (ligne("Payé par", html! { (p.mode()) @if !p.numero.is_empty() { " n° " (p.numero) } }))
            @if !p.banque.is_empty() { (ligne("Banque", html! { (p.banque) })) }
            (ligne("Reçu le", html! { (date(p.le)) }))
            @if let Some(d) = p.remis_le { (ligne("Déposé le", html! { (date(d)) })) }
            (ligne("Enregistré par", html! { (p.auteur) ", " (quand(p.cree_le)) }))
            @if let (Some(d), Some(n)) = (p.clos_le, &p.clos_par) { (ligne(if p.etat == "rejete" { "Rejeté par" } else { "Annulé par" }, html! { (n) ", " (quand(d)) })) (ligne("Motif", html! { (p.motif) })) }
        }
        h2 { "Réparti sur" }
        div.g { @for (n, m) in &parts { div.f { span { (n) } b.num.leger { (euros(*m)) } } } }
        @if p.etat == "recu" && modif {
            h2 { "Dépôt en banque" }
            div.g { (choix("mois", "À déposer en", &p.mois.map(|m| m.to_string()).unwrap_or_default(), &ms)) }
            button.t type="button" hx-post={"/paiements/" (p.id) "/mois"} hx-include="#fm" hx-target="#dlg" { "Changer le mois" }
        }
        @if annulable || rejetable {
            h2 { (if annulable { "Annuler ce paiement" } else { "Chèque refusé par la banque" }) }
            div.g { (champ("motif", "Motif", "", "text", false)) }
            p.foot { "Le montant redevient à régler. Le paiement reste visible, barré, avec votre nom et le motif." }
            @let vers = if annulable { "annuler" } else { "rejeter" };
            button.p.rd.esp type="button" hx-post={"/paiements/" (p.id) "/" (vers)} hx-include="#fm" hx-target="#dlg" { (if annulable { "Annuler le paiement" } else { "Marquer rejeté" }) }
        }
        @if modif && p.etat == "remis" && !rejetable { p.foot { "Ce chèque est déposé : seul le trésorier ou un administrateur peut le marquer rejeté." } }
    }))
}
pub async fn detail(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>) -> Resultat {
    let p = lire_un(&st, id).await?;
    Ok(vue_detail(&st, &u, &p, None).await?.into_response())
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Changement {
    motif: String,
    mois: String,
}
/// Page où revenir : la liste d'où l'on vient, sinon la fiche d'une des personnes concernées.
async fn retour(st: &Etat, h: &HeaderMap, id: i64, m: &str) -> Resultat {
    let p: i64 = sqlx::query_scalar("SELECT a.personne_id FROM affectation x JOIN adhesion a ON a.id = x.adhesion_id WHERE x.reglement_id = $1 ORDER BY 1 LIMIT 1").bind(id).fetch_one(&st.db).await?;
    Ok(revenir(h, &format!("/adherents/{p}?onglet=paiements"), m))
}
async fn clore(st: &Etat, u: &Utilisateur, h: &HeaderMap, id: i64, f: &Changement, vers: &str, depuis: [&str; 2]) -> Resultat {
    let motif = propre(&f.motif, 200);
    let p = lire_un(st, id).await?;
    if motif.is_empty() {
        return Ok(a_corriger(vue_detail(st, u, &p, Some("Indiquez un motif.")).await?));
    }
    let mut tx = st.db.begin().await?;
    let etat: String = sqlx::query_scalar("SELECT etat FROM reglement WHERE id = $1 FOR UPDATE").bind(id).fetch_one(&mut *tx).await?;
    if !depuis.contains(&etat.as_str()) {
        drop(tx);
        let p = lire_un(st, id).await?;
        return Ok(a_corriger(vue_detail(st, u, &p, Some("Impossible : l'état de ce paiement a changé.")).await?));
    }
    sqlx::query("UPDATE reglement SET etat = $1, motif = $2, clos_le = now(), clos_par = $3 WHERE id = $4").bind(vers).bind(&motif).bind(u.id).bind(id).execute(&mut *tx).await?;
    journal::ecrire(&mut tx, Some(u.id), vers, "paiement", Some(id), json!({"texte": format!("{} de {}, motif : {motif}", p.mode(), euros(p.centimes)), "centimes": p.centimes, "depuis": etat})).await?;
    tx.commit().await?;
    retour(st, h, id, vers).await
}
pub async fn annuler(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>, h: HeaderMap, Form(f): Form<Changement>) -> Resultat {
    clore(&st, &u, &h, id, &f, "annule", ["valide", "recu"]).await
}
pub async fn rejeter(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>, h: HeaderMap, Form(f): Form<Changement>) -> Resultat {
    clore(&st, &u, &h, id, &f, "rejete", ["remis", "encaisse"]).await
}
pub async fn changer_mois(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>, h: HeaderMap, Form(f): Form<Changement>) -> Resultat {
    let p = lire_un(&st, id).await?;
    let Some(m) = f.mois.parse::<NaiveDate>().ok().filter(|m| mois_possibles().contains(m)) else {
        return Ok(a_corriger(vue_detail(&st, &u, &p, Some("Choisissez un mois.")).await?));
    };
    let mut tx = st.db.begin().await?;
    let avant: Option<NaiveDate> = sqlx::query_scalar("SELECT mois FROM reglement WHERE id = $1 AND etat = 'recu' FOR UPDATE").bind(id).fetch_optional(&mut *tx).await?.flatten();
    let Some(avant) = avant else {
        drop(tx);
        return Ok(a_corriger(vue_detail(&st, &u, &p, Some("Ce chèque n'est plus en attente de dépôt.")).await?));
    };
    sqlx::query("UPDATE reglement SET mois = $1 WHERE id = $2").bind(m).bind(id).execute(&mut *tx).await?;
    journal::ecrire(&mut tx, Some(u.id), "modification", "paiement", Some(id), json!({"mois": [mois(avant), mois(m)]})).await?;
    tx.commit().await?;
    retour(&st, &h, id, "mois").await
}

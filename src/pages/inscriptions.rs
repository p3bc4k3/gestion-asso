//! Inscription en ligne : le formulaire public des familles, puis la validation par le bureau.
use axum::extract::{Extension, Path, State};
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use axum_extra::extract::Form;
use chrono::{DateTime, Local, NaiveDate};
use maud::{Markup, PreEscaped, html};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::types::Json;

use super::adherents::{ADHERENT, Adherent, Contexte, IMAGE_RESEAUX, IMAGE_STANDARD, auj, ecrire_sante};
use super::documents::{self, Document};
use super::saisie::{Echec, Saisie, creer_tx, reinscrire_tx, valider};
use crate::auth::{jeton, noter_essai};
use crate::droits::{Action, Utilisateur};
use crate::erreurs::{Erreur, Resultat};
use crate::metier::{age, euros, lignes_cotisation, normaliser, trouve};
use crate::vues::{Cadre, Msg, a_corriger, aller, coche, date, feuille, ic, page_simple};
use crate::{Etat, journal};

const MEMBRES_MAX: usize = 8;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub ouverte: bool,
    /// Page publique de dépôt d'un certificat.
    pub depot: bool,
    /// Années de conservation des certificats, puis effacement automatique.
    pub conservation: i32,
    /// Site de l'association, où l'on revient en quittant.
    pub site: String,
    /// Texte du règlement intérieur, montré dans le formulaire.
    pub reglement_texte: String,
    /// Adresse du règlement intérieur à lire avant d'accepter.
    pub reglement: String,
    /// Texte montré après l'envoi : ce qu'il reste à fournir.
    pub fin: String,
    /// Montrer une estimation du montant à la famille.
    pub tarif: bool,
}
impl Default for Options {
    fn default() -> Self {
        Options { ouverte: false, depot: true, conservation: 5, site: String::new(), reglement_texte: String::new(), reglement: String::new(), fin: String::new(), tarif: false }
    }
}
pub async fn options(st: &Etat) -> sqlx::Result<Options> {
    sqlx::query_scalar::<_, Json<Options>>("SELECT inscription FROM reglages").fetch_optional(&st.db).await.map(|o| o.map(|o| o.0).unwrap_or_default())
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Membre {
    nom: String,
    prenom: String,
    sexe: String,
    naissance: String,
    grade: String,
    sante: String,
    pass_code: String,
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Contenu {
    responsable_nom: String,
    responsable_prenom: String,
    tel1: String,
    tel2: String,
    email: String,
    email2: String,
    adresse: String,
    code_postal: String,
    ville: String,
    lieu: String,
    droit_image: String,
    image_reseaux: String,
    membres: Vec<Membre>,
}
/// Ce que le navigateur envoie : une liste par question posée à chaque membre.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Formulaire {
    responsable_nom: String,
    responsable_prenom: String,
    tel1: String,
    tel2: String,
    email: String,
    email2: String,
    adresse: String,
    code_postal: String,
    ville: String,
    lieu: String,
    droit_image: String,
    image_reseaux: String,
    envoi: String,
    reglement: Option<String>,
    /// Champ caché : seul un robot le remplit.
    site: String,
    nom: Vec<String>,
    prenom: Vec<String>,
    sexe: Vec<String>,
    naissance: Vec<String>,
    grade: Vec<String>,
    sante: Vec<String>,
    pass_code: Vec<String>,
}
impl Formulaire {
    fn contenu(&self) -> Contenu {
        let net = |t: &str, max: usize| t.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| !c.is_control()).take(max).collect::<String>();
        let c = self;
        let n = self.prenom.len().min(MEMBRES_MAX);
        let l = |v: &Vec<String>, i: usize, max: usize| net(v.get(i).map_or("", |x| x), max);
        Contenu {
            responsable_nom: net(&c.responsable_nom, 60), responsable_prenom: net(&c.responsable_prenom, 60), tel1: net(&c.tel1, 30), tel2: net(&c.tel2, 30),
            email: net(&c.email, 200), email2: net(&c.email2, 200), adresse: net(&c.adresse, 200), code_postal: net(&c.code_postal, 12), ville: net(&c.ville, 80),
            lieu: net(&c.lieu, 20), droit_image: net(&c.droit_image, 3), image_reseaux: net(&c.image_reseaux, 3),
            membres: (0..n).map(|i| Membre { nom: l(&self.nom, i, 80), prenom: l(&self.prenom, i, 80), sexe: l(&self.sexe, i, 1), naissance: l(&self.naissance, i, 10), grade: l(&self.grade, i, 40), sante: l(&self.sante, i, 1000), pass_code: l(&self.pass_code, i, 40) }).collect(),
        }
    }
}
impl Contenu {
    /// Une fiche par membre, avec les mêmes règles que la saisie du bureau.
    fn saisie(&self, m: &Membre, c: &Contexte) -> Saisie {
        let seul = |m: &Membre| m.naissance.parse::<NaiveDate>().is_ok_and(|n| age(auj(), n) >= 18);
        let responsable = format!("{} {}", self.responsable_prenom, self.responsable_nom);
        // Un adulte qui s'inscrit lui-même n'a pas de responsable.
        let adultes = self.membres.iter().all(seul) && self.membres.iter().any(|m| normaliser(&format!("{} {}", m.prenom, m.nom)) == normaliser(&responsable));
        Saisie {
            nom: m.nom.clone(), prenom: m.prenom.clone(), naissance: m.naissance.clone(), sexe: m.sexe.clone(), grade: m.grade.clone(), lieu: self.lieu.clone(), pass_code: m.pass_code.clone(),
            responsable: if adultes { String::new() } else { responsable.trim().to_string() },
            tel1: self.tel1.clone(), tel2: self.tel2.clone(), email: self.email.clone(), email2: self.email2.clone(), adresse: self.adresse.clone(), code_postal: self.code_postal.clone(), ville: self.ville.clone(),
            federation: c.federations.first().cloned().unwrap_or_default(),
            reglement: Some("1".into()), droit_image: (self.droit_image == "oui").then(|| "1".into()), image_reseaux: (self.image_reseaux == "oui").then(|| "1".into()),
            ..Default::default()
        }
    }
    fn verifier(&self, c: &Contexte) -> Result<(), String> {
        if [&self.responsable_nom, &self.responsable_prenom, &self.tel1, &self.email, &self.adresse, &self.code_postal, &self.ville].iter().any(|t| t.is_empty()) {
            return Err("Il manque une information sur le responsable : nom, prénom, téléphone, e-mail ou adresse.".into());
        }
        if [&self.droit_image, &self.image_reseaux].iter().any(|x| !["oui", "non"].contains(&x.as_str())) {
            return Err("Répondez aux deux questions sur le droit à l'image.".into());
        }
        if self.membres.is_empty() {
            return Err("Ajoutez au moins une personne à inscrire.".into());
        }
        let mut vus = vec![];
        for (i, m) in self.membres.iter().enumerate() {
            let qui = if m.prenom.is_empty() { format!("Personne {}", i + 1) } else { m.prenom.clone() };
            if m.sexe.is_empty() || (m.grade.is_empty() && !c.grades.is_empty()) {
                return Err(format!("{qui} : indiquez le sexe et le grade."));
            }
            valider(self.saisie(m, c), c).map_err(|(_, e)| format!("{qui} : {e}"))?;
            let cle = (normaliser(&format!("{} {}", m.prenom, m.nom)), &m.naissance);
            if vus.contains(&cle) {
                return Err(format!("{qui} apparaît deux fois."));
            }
            vus.push(cle);
        }
        Ok(())
    }
    fn resume(&self) -> String {
        let l: Vec<String> = self.membres.iter().map(|m| format!("{} {}", m.prenom, m.nom)).collect();
        l.join(", ")
    }
    /// Montant par membre. `deja` : membres de la famille déjà inscrits cette saison.
    fn montants(&self, c: &Contexte, deja: i64) -> Vec<Option<i64>> {
        self.membres.iter().enumerate().map(|(i, m)| {
            let ne: NaiveDate = m.naissance.parse().ok()?;
            let mut l = lignes_cotisation(&c.tarif, &c.situation(ne, &m.grade, deja + i as i64 > 0, !m.pass_code.is_empty()));
            l.extend(c.lignes_licence(ne, c.federations.first().map_or("", |f| f), false));
            Some(l.iter().map(|x| x.1).sum())
        }).collect()
    }
}

// ---- Page publique ----
fn q(nom: &str, titre: &str, v: &str, genre: &str, requis: bool, remplir: &str) -> Markup {
    html! { label.f { span { (titre) } input name=(nom) value=(v) type=(genre) required[requis] placeholder=[(!requis).then_some("Facultatif")] autocomplete=(remplir) maxlength="200"; } }
}
fn liste(nom: &str, titre: &str, v: &str, o: &[(&str, &str)]) -> Markup {
    html! { label.f { span { (titre) } select name=(nom) required { option value="" { "Choisir" } @for (k, t) in o { option value=(k) selected[*k == v] { (t) } } } } }
}
fn bloc_membre(m: &Membre, c: &Contexte) -> Markup {
    let grades: Vec<(&str, &str)> = c.grades.iter().map(|g| (g.as_str(), g.as_str())).collect();
    html! {
        section.membre {
            div.tetm { h2 { "Personne à inscrire" } button.t.ko type="button" data-retirer-membre="" { "Retirer" } }
            div.g {
                (q("prenom", "Prénom", &m.prenom, "text", true, "off")) (q("nom", "Nom", &m.nom, "text", true, "off"))
                (q("naissance", "Date de naissance", &m.naissance, "date", true, "off")) (liste("sexe", "Sexe", &m.sexe, &[("F", "Féminin"), ("M", "Masculin")]))
                @if grades.is_empty() { input type="hidden" name="grade" value=""; } @else { (liste("grade", "Grade actuel", &m.grade, &grades)) }
                (q("pass_code", "Code Pass'Sport", &m.pass_code, "text", false, "off"))
            }
            label.zone { span { "Allergies, asthme ou autre information de santé utile au professeur" } textarea name="sante" rows="2" maxlength="1000" placeholder="Ne rien écrire s'il n'y a rien à signaler" { (m.sante) } }
        }
    }
}
const OUI_NON: [(&str, &str); 2] = [("oui", "J'autorise"), ("non", "Je refuse")];
fn vue(k: &Contenu, envoi: &str, accepte: bool, o: &Options, c: &Contexte, erreur: Option<&str>) -> Markup {
    let lieux: Vec<(String, &str)> = c.lieux.iter().map(|l| (l.0.to_string(), l.1.as_str())).collect();
    let lieux: Vec<(&str, &str)> = lieux.iter().map(|l| (l.0.as_str(), l.1)).collect();
    let vide = [Membre::default()];
    html! {
        form #fi hx-post="/inscription" hx-target="this" hx-swap="outerHTML show:window:top" hx-disabled-elt="find button.p" hx-disinherit="hx-disabled-elt" {
            @if let Some(e) = erreur { p.msg.ko role="alert" { (e) } }
            // Dans le formulaire : ces liens disparaissent une fois la demande envoyée.
            a.t href="/inscription/quitter" data-quitter="" { "Quitter" }
            @if o.depot { p.foot { "Déjà inscrit ? " a href="/certificat" { "Déposer seulement un certificat ou une attestation" } } }
            input type="hidden" name="envoi" value=(envoi);
            div.cache aria-hidden="true" { input name="site" tabindex="-1" autocomplete="off"; }
            h2 { "Responsable légal, ou vous-même si vous êtes majeur" }
            div.g {
                (q("responsable_prenom", "Prénom", &k.responsable_prenom, "text", true, "given-name")) (q("responsable_nom", "Nom", &k.responsable_nom, "text", true, "family-name"))
                (q("tel1", "Téléphone", &k.tel1, "tel", true, "tel")) (q("tel2", "Autre téléphone", &k.tel2, "tel", false, "off"))
                (q("email", "E-mail", &k.email, "email", true, "email")) (q("email2", "Autre e-mail", &k.email2, "email", false, "off"))
            }
            h2 { "Adresse" }
            div.g { (q("adresse", "Adresse", &k.adresse, "text", true, "street-address")) (q("code_postal", "Code postal", &k.code_postal, "text", true, "postal-code")) (q("ville", "Ville", &k.ville, "text", true, "address-level2")) }
            div #membres { @for m in if k.membres.is_empty() { &vide[..] } else { &k.membres[..] } { (bloc_membre(m, c)) } }
            button.p.sec.esp type="button" hx-get="/inscription/membre" hx-target="#membres" hx-swap="beforeend" { "Ajouter une autre personne" }
            h2 { "Lieu principal" }
            div.g { (liste("lieu", "Où ?", &k.lieu, &lieux)) }
            h2 { "Règlement intérieur" }
            @if !o.reglement_texte.is_empty() { div.lecture tabindex="0" role="region" aria-label="Texte du règlement intérieur" { (avec_liens(&o.reglement_texte)) } }
            @if !o.reglement.is_empty() { p.foot { a href=(o.reglement) target="_blank" rel="noopener" { "Ouvrir le règlement intérieur" } } }
            div.g { (coche("reglement", "J'ai lu et j'accepte le règlement intérieur", accepte, true)) }
            h2 { "Droit à l'image" }
            div.g { (liste("droit_image", "Usage standard", &k.droit_image, &OUI_NON)) (liste("image_reseaux", "Réseaux sociaux", &k.image_reseaux, &OUI_NON)) }
            p.foot { "Photos et vidéos prises pendant les cours et les compétitions. Usage standard : " (IMAGE_STANDARD.to_lowercase()) ". Réseaux sociaux : " (IMAGE_RESEAUX) ". Chaque réponse est indépendante et peut être changée à tout moment." }
            @if o.tarif { div hx-post="/inscription/tarif" hx-trigger="load, change from:#fi delay:300ms" hx-include="#fi" hx-target="this" hx-swap="innerHTML" {} }
            button.p.esp type="submit" { "Envoyer la demande" }
            a.t.esp href="/inscription/quitter" data-quitter="" { "Quitter sans envoyer" }
            p.foot { "Ces informations servent uniquement à gérer l'inscription. Elles sont lues par le bureau et, pour la santé, par les personnes autorisées. Vous pouvez demander à les voir, les corriger ou les supprimer." }
        }
    }
}
async fn habiller(st: &Etat, c: &Contexte, contenu: Markup) -> anyhow::Result<Markup> {
    let nom: String = sqlx::query_scalar("SELECT nom FROM reglages").fetch_one(&st.db).await?;
    Ok(page_simple(&format!("Inscription {}", c.saison.replace('-', "\u{2011}")), html! {
        p.sub { (nom) }
        @if !st.cookie_sur { p.msg.ko { "Ceci est un essai. N'écrivez que des informations inventées." } }
        (contenu)
    }))
}
pub async fn page(State(st): State<Etat>) -> Resultat {
    let o = options(&st).await?;
    if !sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM reglages)").fetch_one(&st.db).await? {
        return Err(Erreur::Introuvable);
    }
    let c = Contexte::charger(&st.db).await?;
    let mut k = Contenu::default();
    if c.lieux.len() == 1 {
        k.lieu = c.lieux[0].0.to_string();
    }
    let corps = if o.ouverte { vue(&k, &jeton(), false, &o, &c, None) } else { html! { p.msg { "Les inscriptions en ligne ne sont pas ouvertes pour le moment. Contactez l'association." } } };
    Ok(habiller(&st, &c, html! {
        (corps)
        @if !o.ouverte && o.depot { p.foot { a href="/certificat" { "Déposer un certificat ou une attestation" } } }
    }).await?.into_response())
}
#[derive(Deserialize)]
pub struct Fin {
    fini: Option<String>,
}
/// Dernière page : après un envoi, ou en partant sans envoyer.
pub async fn quitter(State(st): State<Etat>, axum::extract::Query(q): axum::extract::Query<Fin>) -> Resultat {
    let o = options(&st).await?;
    let fini = q.fini.is_some();
    Ok(page_simple(if fini { "C'est terminé" } else { "Inscription quittée" }, html! {
        p.sub { (if fini { "Merci. Vous pouvez fermer cette page." } else { "Rien n'a été envoyé. Vous pouvez fermer cette page." }) }
        @if !o.site.is_empty() { a.p.esp.bt href=(o.site) target="_top" { "Retour au site" } }
        @if !fini { a.t.esp href="/inscription" { "Recommencer l'inscription" } }
    }).into_response())
}
pub async fn membre(State(st): State<Etat>) -> Resultat {
    if !options(&st).await?.ouverte {
        return Err(Erreur::Introuvable);
    }
    Ok(bloc_membre(&Membre::default(), &Contexte::charger(&st.db).await?).into_response())
}
pub async fn tarif(State(st): State<Etat>, Form(f): Form<Formulaire>) -> Resultat {
    let o = options(&st).await?;
    if !o.ouverte || !o.tarif {
        return Err(Erreur::Introuvable);
    }
    let c = Contexte::charger(&st.db).await?;
    let k = f.contenu();
    let l: Vec<(&str, i64)> = k.membres.iter().zip(k.montants(&c, 0)).filter_map(|(m, x)| x.map(|x| (m.prenom.as_str(), x))).collect();
    Ok(html! { @if !l.is_empty() {
        h2 { "Estimation" }
        div.g { @for (p, m) in &l { div.f { span { (if p.is_empty() { "Inscription" } else { p }) } b.num.leger { (euros(*m)) } } } div.f { span { b { "Total" } } b.num { (euros(l.iter().map(|x| x.1).sum())) } } }
        p.foot { "Le bureau confirme le montant après vérification." }
    } }.into_response())
}
fn avec_liens(t: &str) -> Markup {
    html! { @for l in t.lines() { p { @for (i, m) in l.split(' ').enumerate() { @if i > 0 { " " } @if m.starts_with("https://") { a href=(m) target="_blank" rel="noopener" { (m) } } @else { (m) } } } } }
}
pub async fn envoyer(State(st): State<Etat>, Form(f): Form<Formulaire>) -> Resultat {
    let o = options(&st).await?;
    if !o.ouverte {
        return Err(Erreur::Introuvable);
    }
    let c = Contexte::charger(&st.db).await?;
    let k = f.contenu();
    let refuser = |e: &str| Ok(a_corriger(vue(&k, &f.envoi, f.reglement.is_some(), &o, &c, Some(e))));
    if f.prenom.len() > MEMBRES_MAX {
        return refuser(&format!("{MEMBRES_MAX} personnes au plus par demande. Faites une seconde demande pour les autres."));
    }
    // Le même message partout : la page ne dit jamais si une famille est déjà connue.
    let merci = |depot: Option<&str>| html! { div #fi {
        p.msg { b { "Votre demande est envoyée." } " Le bureau la vérifie avant de confirmer l'inscription." }
        div.g { @for m in &k.membres { div.r { div { strong { (m.prenom) " " (m.nom) } } } } }
        @if !o.fin.is_empty() || depot.is_some() { h2 { "Ce qu'il reste à faire" } }
        (avec_liens(&o.fin))
        @if let Some(j) = depot { a.p.esp.bt href={"/depot/" (j)} target="_top" { "Déposer le certificat ou l'attestation" } p.foot { "Vous pouvez aussi le faire plus tard : gardez l'adresse de la page qui s'ouvre. Elle est valable 60 jours." } }
        a.t.esp href="/inscription/quitter?fini=1" { "Terminer" }
    } };
    if !f.site.is_empty() {
        return Ok(merci(None).into_response());
    }
    if let Err(e) = k.verifier(&c) {
        return refuser(&e);
    }
    if f.reglement.is_none() {
        return refuser("Acceptez le règlement intérieur pour envoyer la demande.");
    }
    if f.envoi.len() != 64 {
        return refuser("Rechargez la page, puis recommencez.");
    }
    // Envoi répété (réseau coupé) : rien de plus n'est créé, mais le lien de dépôt est redonné.
    let connu: Option<(i64, bool)> = sqlx::query_as("SELECT id, etat = 'attente' FROM demande WHERE envoi = $1").bind(&f.envoi).fetch_optional(&st.db).await?;
    if let Some((d, attente)) = connu {
        let lien = if attente { Some(documents::creer_lien(&mut *st.db.acquire().await?, documents::Cible::Demande(d)).await?) } else { None };
        return Ok(merci(lien.as_deref()).into_response());
    }
    // Contre les envois en masse : par adresse, puis pour toute la page.
    if !noter_essai(&st.db, &format!("inscription:{}", normaliser(&k.email)), 5).await? || !noter_essai(&st.db, "inscription", 200).await? {
        return refuser("Trop de demandes pour le moment. Réessayez dans 15 minutes.");
    }
    let mut tx = st.db.begin().await?;
    let neuve: Option<i64> = sqlx::query_scalar("INSERT INTO demande (saison_id, envoi, resume, contenu) VALUES ($1,$2,$3,$4) ON CONFLICT (envoi) DO NOTHING RETURNING id").bind(c.saison_id).bind(&f.envoi).bind(k.resume()).bind(Json(&k)).fetch_optional(&mut *tx).await?;
    let lien = match neuve {
        Some(d) => Some(documents::creer_lien(&mut tx, documents::Cible::Demande(d)).await?),
        None => None,
    };
    tx.commit().await?;
    Ok(merci(lien.as_deref()).into_response())
}

// ---- Bureau ----
pub async fn en_attente(st: &Etat) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT count(*) FROM demande WHERE etat = 'attente'").fetch_one(&st.db).await
}
pub async fn demandes(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, axum::extract::Query(m): axum::extract::Query<Msg>, h: HeaderMap) -> Resultat {
    #[derive(sqlx::FromRow)]
    struct Ligne {
        id: i64,
        resume: String,
        cree_le: DateTime<Local>,
        etat: String,
        par: Option<String>,
    }
    let o = options(&st).await?;
    let l: Vec<Ligne> = sqlx::query_as("SELECT d.id, d.resume, d.cree_le, d.etat, u.nom AS par FROM demande d LEFT JOIN utilisateur u ON u.id = d.traite_par WHERE d.etat = 'attente' OR d.traite_le > now() - interval '30 days' ORDER BY d.etat <> 'attente', d.id DESC LIMIT 200").fetch_all(&st.db).await?;
    let (attente, faites): (Vec<_>, Vec<_>) = l.iter().partition(|d| d.etat == "attente");
    let lien = documents::adresse(&st, &h, "/inscription");
    let cadre = Cadre::charger(&st, &u, "demandes", m.m).await?;
    Ok(cadre.page("Inscriptions en ligne", html! {
        h1 { "Inscriptions en ligne" }
        h2 { "À valider" }
        div.g {
            @for d in &attente { button.r hx-get={"/demandes/" (d.id)} hx-target="#dlg" { div { strong { (d.resume) } small { "Reçue le " (d.cree_le.format("%d/%m/%Y à %H:%M")) } } (ic("suite")) } }
            @if attente.is_empty() { p.empty { "Aucune demande en attente" } }
        }
        h2 { "Liens à donner aux familles" }
        div.g {
            @if o.ouverte { label.f { span { "Inscription" } input #lien readonly value=(lien) aria-label="Lien d'inscription"; button.t type="button" data-copier="#lien" { "Copier" } } }
            @else { p.empty { "Les inscriptions en ligne sont fermées" } }
            @if o.depot { label.f { span { "Certificat seul" } input #lien2 readonly value=(documents::adresse(&st, &h, "/certificat")) aria-label="Lien de dépôt de certificat"; button.t type="button" data-copier="#lien2" { "Copier" } } }
            @if u.peut(Action::Administrer) { button.r.t hx-get="/reglages/inscription" hx-target="#dlg" { "Ouvrir, fermer et régler le formulaire" } }
        }
        @if o.ouverte { p.foot { a href="/inscription" target="_blank" { "Voir le formulaire" } " comme une famille." } }
        @if o.ouverte || o.depot {
            h2 { "Intégrer au site du club" }
            @if let Some(site) = crate::auth::origines(&o.site) {
                p.foot { "Collez ce code dans la page de votre site, à la place de l'ancien formulaire. Autorisé pour : " (site.replace(' ', " et ")) "." }
                @for (i, (oui, titre, chemin)) in [(o.ouverte, "Formulaire d'inscription", "/inscription"), (o.depot, "Dépôt de certificat", "/certificat")].into_iter().enumerate() { @if oui {
                    @let code = format!("<iframe src=\"{}\" title=\"{titre}\" width=\"100%\" height=\"2200\" frameborder=\"0\"></iframe>\n<script src=\"{}\" async></script>", documents::adresse(&st, &h, chemin), documents::adresse(&st, &h, "/static/integrer.js"));
                    label.zone { span { (titre) } textarea id={"code" (i)} readonly rows="6" { (code) } }
                    button.t type="button" data-copier={"#code" (i)} { "Copier le code" }
                } }
            } @else { p.foot { "Indiquez d'abord l'adresse du site du club dans les réglages du formulaire : lui seul pourra afficher la page." } }
        }
        @if !faites.is_empty() {
            h2 { "Traitées depuis 30 jours" }
            div.g { @for d in &faites { div.r { div { strong { (d.resume) } small { (if d.etat == "acceptee" { "Acceptée" } else { "Refusée" }) @if let Some(p) = &d.par { " par " (p) } } } } } }
        }
    }).into_response())
}

struct Dossier {
    resume: String,
    k: Contenu,
    /// Par membre : fiches proposées, et celle qui correspond exactement.
    fiches: Vec<(Vec<Adherent>, Option<i64>)>,
    /// Familles proposées, la plus probable d'abord.
    familles: Vec<(i64, String, i64)>,
    ancienne: Option<Adherent>,
    documents: Vec<Document>,
}
async fn dossier(st: &Etat, c: &Contexte, id: i64) -> Resultat<Dossier> {
    let (resume, k): (String, Json<Contenu>) = sqlx::query_as("SELECT resume, contenu FROM demande WHERE id = $1 AND etat = 'attente'").bind(id).fetch_optional(&st.db).await?.ok_or(Erreur::Introuvable)?;
    let k = k.0;
    let tous: Vec<Adherent> = sqlx::query_as(ADHERENT).bind(c.saison_id).fetch_all(&st.db).await?;
    let chiffres = |t: &str| t.chars().filter(|c| c.is_ascii_digit()).collect::<String>();
    let mut fiches = vec![];
    let mut fam: Vec<i64> = vec![];
    for m in &k.membres {
        let nom = format!("{} {}", m.prenom, m.nom);
        let ne = m.naissance.parse::<NaiveDate>().ok();
        let pareil = |a: &Adherent| { let x = format!("{} {}", a.prenom, a.nom); trouve(&nom, &x) && trouve(&x, &nom) };
        let exact = tous.iter().find(|a| Some(a.naissance) == ne && pareil(a)).map(|a| a.id);
        let l: Vec<Adherent> = tous.iter().filter(|a| pareil(a) || (Some(a.naissance) == ne && (normaliser(&a.nom) == normaliser(&m.nom) || normaliser(&a.prenom) == normaliser(&m.prenom)))).cloned().collect();
        fam.extend(l.iter().filter(|a| Some(a.id) == exact).map(|a| a.famille_id));
        fiches.push((l, exact));
    }
    fam.extend(tous.iter().filter(|a| !k.email.is_empty() && normaliser(&a.email) == normaliser(&k.email)).map(|a| a.famille_id));
    let tel = chiffres(&k.tel1);
    fam.extend(tous.iter().filter(|a| tel.len() >= 9 && [&a.tel, &a.tel1, &a.tel2].iter().any(|t| chiffres(t) == tel)).map(|a| a.famille_id));
    let mut familles: Vec<(i64, String, i64)> = vec![];
    for f in fam {
        if !familles.iter().any(|x| x.0 == f) {
            let l: Vec<&Adherent> = tous.iter().filter(|a| a.famille_id == f).collect();
            familles.push((f, l.iter().map(|a| format!("{} {}", a.prenom, a.nom)).collect::<Vec<_>>().join(", "), l.iter().filter(|a| a.adhesion_id.is_some()).count() as i64));
        }
    }
    let ancienne = familles.first().and_then(|f| tous.iter().find(|a| a.famille_id == f.0).cloned());
    let documents = documents::de_la_demande(st, id).await?;
    Ok(Dossier { resume, k, fiches, familles, ancienne, documents })
}
fn vue_demande(id: i64, d: &Dossier, c: &Contexte, u: &Utilisateur, e: Option<&str>) -> Markup {
    let k = &d.k;
    let montants = k.montants(c, d.familles.first().map_or(0, |f| f.2));
    let lieu = k.lieu.parse::<i64>().ok().and_then(|l| c.lieux.iter().find(|x| x.0 == l)).map_or("", |l| &l.1);
    let ligne = |t: &str, v: &str| html! { @if !v.is_empty() { div.f { span { (t) } span.v { (v) } } } };
    let nouveau = k.membres.first().map(|m| k.saisie(m, c)).unwrap_or_default();
    let change: Vec<(&str, &str, &str)> = d.ancienne.iter().flat_map(|a| [("Responsable", &a.responsable, &nouveau.responsable), ("Téléphone", &a.tel1, &nouveau.tel1), ("E-mail", &a.email, &nouveau.email), ("Adresse", &a.adresse, &nouveau.adresse), ("Ville", &a.ville, &nouveau.ville)]).filter(|x| !x.1.is_empty() && normaliser(x.1) != normaliser(x.2)).map(|x| (x.0, x.1.as_str(), x.2.as_str())).collect();
    feuille("Demande d'inscription", Some(&format!("/demandes/{id}/accepter")), e, html! {
        @for (rang, ((m, (l, exact)), x)) in k.membres.iter().zip(&d.fiches).zip(&montants).enumerate() {
            @let deposes: Vec<&Document> = d.documents.iter().filter(|d| d.rang == Some(rang as i32)).collect();
            @let ne = m.naissance.parse::<NaiveDate>().ok();
            @let deja = l.iter().any(|a| Some(a.id) == *exact && a.adhesion_id.is_some());
            h2 { (m.prenom) " " (m.nom) }
            div.g {
                @if let Some(n) = ne { (ligne("Naissance", &format!("{}, {} ans", date(n), age(auj(), n)))) (ligne("Catégorie", c.categorie(n).map_or("", |k| &k.nom))) }
                (ligne("Sexe", match m.sexe.as_str() { "F" => "Féminin", _ => "Masculin" })) (ligne("Grade", &m.grade)) (ligne("Pass'Sport", &m.pass_code))
                @if !m.sante.is_empty() { (ligne("Santé", if u.peut(Action::VoirSante) { &m.sante } else { "Renseignée, lecture réservée" })) }
                (ligne("Certificat", &if deposes.is_empty() { "Pas encore déposé".to_string() } else { format!("Déposé, {} fichier{}", deposes.len(), if deposes.len() > 1 { "s" } else { "" }) }))
                @if let Some(x) = x { (ligne("À régler", &euros(*x))) }
                label.f { span { "Que faire ?" } select name="choix" {
                    option value="nouveau" selected[exact.is_none()] disabled[exact.is_some()] { "Créer une fiche" }
                    @for a in l { option value=(a.id) disabled[a.adhesion_id.is_some()] selected[Some(a.id) == *exact && !deja] { "Reprendre " (a.prenom) " " (a.nom) ", né(e) le " (date(a.naissance)) @if a.adhesion_id.is_some() { " (déjà inscrit)" } } }
                    option value="non" selected[deja] { "Ne pas inscrire" }
                } }
            }
            @if !deposes.is_empty() { p.foot { "Le document se vérifie après l'acceptation, depuis la fiche ou l'accueil." } }
            @if deja { p.foot.att { "Déjà inscrit cette saison." } }
            @else if exact.is_some() { p.foot { "Déjà connu : sa fiche sera reprise, avec son historique." } }
            @else if !l.is_empty() { p.foot.att { "Une fiche ressemblante existe. Vérifiez avant de créer." } }
        }
        h2 { "Famille" }
        div.g {
            (ligne("Responsable", &format!("{} {}", k.responsable_prenom, k.responsable_nom))) (ligne("Téléphone", &k.tel1)) (ligne("Autre téléphone", &k.tel2)) (ligne("E-mail", &k.email)) (ligne("Autre e-mail", &k.email2))
            (ligne("Adresse", &format!("{}, {} {}", k.adresse, k.code_postal, k.ville))) (ligne("Lieu principal", lieu)) (ligne("Image, standard", if k.droit_image == "oui" { "Autorisé" } else { "Refusé" })) (ligne("Image, réseaux sociaux", if k.image_reseaux == "oui" { "Autorisé" } else { "Refusé" }))
            label.f { span { "Rattacher à" } select name="famille" { @for (i, (f, t, _)) in d.familles.iter().enumerate() { option value=(f) selected[i == 0] { (t) } } option value="" { "Nouvelle famille" } } }
        }
        @if !change.is_empty() { p.foot.att { "Coordonnées qui seront remplacées : " @for (i, (t, a, n)) in change.iter().enumerate() { @if i > 0 { " ; " } (t) " « " (a) " » par « " (n) " »" } "." } }
        button.p.esp { "Accepter" }
        button.t.ko type="button" hx-post={"/demandes/" (id) "/refuser"} hx-target="#dlg" hx-confirm={"Refuser la demande de " (d.resume) " ? Ses informations seront effacées."} { "Refuser et effacer" }
    })
}
pub async fn demande(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    let d = dossier(&st, &c, id).await?;
    if u.peut(Action::VoirSante) && d.k.membres.iter().any(|m| !m.sante.is_empty()) {
        journal::ecrire(&mut *st.db.acquire().await?, Some(u.id), "consultation", "demande", Some(id), json!({"texte": d.resume})).await?;
    }
    Ok(vue_demande(id, &d, &c, &u, None).into_response())
}
#[derive(Deserialize)]
pub struct Decision {
    #[serde(default)]
    choix: Vec<String>,
    #[serde(default)]
    famille: String,
}
pub async fn accepter(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>, Form(q): Form<Decision>) -> Resultat {
    let c = Contexte::charger(&st.db).await?;
    match accepter_dans(&st, &c, u.id, id, &q).await {
        Ok(()) => Ok(aller("/demandes?m=acceptee")),
        Err(Echec::Refus(e)) => Ok(a_corriger(vue_demande(id, &dossier(&st, &c, id).await?, &c, &u, Some(&e)))),
        Err(Echec::Panne(e)) => Err(e),
    }
}
async fn accepter_dans(st: &Etat, c: &Contexte, auteur: i64, id: i64, q: &Decision) -> Result<(), Echec> {
    let refus = |m: String| Err(Echec::Refus(m));
    let mut tx = st.db.begin().await?;
    let d: Option<(String, Json<Contenu>)> = sqlx::query_as("SELECT resume, contenu FROM demande WHERE id = $1 AND etat = 'attente' FOR UPDATE").bind(id).fetch_optional(&mut *tx).await?;
    let (resume, Json(k)) = d.ok_or(Echec::Panne(Erreur::Introuvable))?;
    if q.choix.len() != k.membres.len() {
        return Err(Echec::Panne(Erreur::Introuvable));
    }
    if q.choix.iter().all(|x| x == "non") {
        return refus("Personne n'est à inscrire. Utilisez « Refuser et effacer » si la demande est inutile.".into());
    }
    let mut famille: Option<i64> = q.famille.parse().ok();
    for (m, x) in k.membres.iter().zip(&q.choix) {
        if let Ok(p) = x.parse::<i64>() {
            let f: i64 = sqlx::query_scalar("SELECT famille_id FROM personne WHERE id = $1").bind(p).fetch_optional(&mut *tx).await?.ok_or(Echec::Panne(Erreur::Introuvable))?;
            if famille.is_some_and(|x| x != f) {
                return refus(format!("La fiche choisie pour {} appartient à une autre famille.", m.prenom));
            }
            famille = Some(f);
        }
    }
    let (mut faits, mut places) = (vec![], vec![]);
    for (rang, (m, x)) in k.membres.iter().zip(&q.choix).enumerate() {
        if x == "non" {
            continue;
        }
        let mut s = k.saisie(m, c);
        s.famille = famille.map(|f| f.to_string()).unwrap_or_default();
        let qui = |e: Echec| if let Echec::Refus(t) = e { Echec::Refus(format!("{} : {t}", m.prenom)) } else { e };
        let personne = match x.parse::<i64>() {
            Ok(p) => {
                let (version, tel, derniere): (i32, String, Option<String>) = sqlx::query_as("SELECT p.version, p.tel, (SELECT a.federation FROM adhesion a JOIN saison s ON s.id = a.saison_id WHERE a.personne_id = p.id ORDER BY s.annee DESC LIMIT 1) FROM personne p WHERE p.id = $1").bind(p).fetch_one(&mut *tx).await?;
                s.version = version.to_string();
                s.tel = tel;
                if let Some(f) = derniere.filter(|f| c.licences().contains(f)) {
                    s.federation = f;
                }
                let v = valider(s, c).map_err(|(_, e)| qui(Echec::Refus(e)))?;
                reinscrire_tx(&mut tx, c, auteur, p, &v).await.map_err(qui)?;
                p
            }
            Err(_) => {
                let v = valider(s, c).map_err(|(_, e)| qui(Echec::Refus(e)))?;
                creer_tx(&mut tx, c, auteur, &v).await.map_err(qui)?
            }
        };
        if famille.is_none() {
            famille = Some(sqlx::query_scalar("SELECT famille_id FROM personne WHERE id = $1").bind(personne).fetch_one(&mut *tx).await?);
        }
        // Rien d'écrit par la famille ne veut pas dire « plus rien » : l'ancienne information reste.
        if !m.sante.is_empty() {
            ecrire_sante(&mut tx, auteur, personne, &m.sante).await?;
        }
        faits.push(m.prenom.as_str());
        places.push((rang as i32, personne));
    }
    documents::ranger(&mut tx, id, famille.ok_or(Echec::Panne(Erreur::Introuvable))?, &places).await?;
    clore(&mut tx, auteur, id, "acceptee", &format!("{resume} : inscrits {}", faits.join(", "))).await?;
    tx.commit().await?;
    Ok(())
}
async fn clore(c: &mut sqlx::PgConnection, auteur: i64, id: i64, etat: &str, texte: &str) -> sqlx::Result<()> {
    sqlx::query("UPDATE demande SET etat = $1, traite_par = $2, traite_le = now(), contenu = '{}' WHERE id = $3").bind(etat).bind(auteur).bind(id).execute(&mut *c).await?;
    journal::ecrire(c, Some(auteur), etat, "demande", Some(id), json!({"texte": texte})).await
}
pub async fn refuser(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Path(id): Path<i64>) -> Resultat {
    let mut tx = st.db.begin().await?;
    let r: Option<String> = sqlx::query_scalar("SELECT resume FROM demande WHERE id = $1 AND etat = 'attente' FOR UPDATE").bind(id).fetch_optional(&mut *tx).await?;
    documents::effacer(&mut tx, id).await?;
    clore(&mut tx, u.id, id, "refusee", &r.ok_or(Erreur::Introuvable)?).await?;
    tx.commit().await?;
    Ok(aller("/demandes?m=refusee"))
}

// ---- Réglages ----
#[derive(Deserialize)]
pub struct Reglage {
    ouverte: Option<String>,
    tarif: Option<String>,
    depot: Option<String>,
    #[serde(default)]
    conservation: String,
    #[serde(default)]
    site: String,
    #[serde(default)]
    reglement_texte: String,
    reglement: String,
    fin: String,
}
fn vue_reglage(o: &Options, lien: &str, e: Option<&str>) -> Markup {
    let qr = qrcode::QrCode::new(lien).ok().map(|q| q.render::<qrcode::render::svg::Color>().min_dimensions(200, 200).build());
    feuille("Formulaire d'inscription", Some("/reglages/inscription"), e, html! {
        div.g { (coche("ouverte", "Inscriptions ouvertes", o.ouverte, false)) (coche("depot", "Page de dépôt de certificat ouverte", o.depot, false)) (coche("tarif", "Montrer une estimation du montant", o.tarif, false)) }
        h2 { "Règlement intérieur" }
        label.zone { textarea name="reglement_texte" rows="8" maxlength="20000" aria-label="Texte du règlement intérieur" placeholder="Collez ici le texte à lire avant d'accepter" { (o.reglement_texte) } }
        div.g { label.f { span { "Ou un lien" } input name="reglement" type="url" value=(o.reglement) placeholder="https://… (facultatif)" aria-label="Adresse du règlement intérieur"; } }
        h2 { "Certificats et retour" }
        div.g {
            label.f { span { "Effacer les certificats après" } select name="conservation" { @for n in 1..=10 { option value=(n) selected[n == o.conservation] { (n) " an" @if n > 1 { "s" } } } } }
            label.f { span { "Site du club" } input name="site" type="url" value=(o.site) placeholder="https://… (facultatif)"; }
        }
        h2 { "Message après l'envoi" }
        label.zone { textarea name="fin" rows="5" maxlength="1500" aria-label="Message après l'envoi" { (o.fin) } }
        p.foot { "Un bouton pour déposer le certificat ou l'attestation est ajouté tout seul en dessous. Une adresse en https:// devient un lien." }
        button.p.esp { "Enregistrer" }
        @if let Some(q) = qr { h2 { "À afficher au club" } div.qr role="img" aria-label="QR code du formulaire" { (PreEscaped(q)) } p.foot { (lien) } }
    })
}
pub async fn reglage(State(st): State<Etat>, h: HeaderMap) -> Resultat {
    Ok(vue_reglage(&options(&st).await?, &documents::adresse(&st, &h, "/inscription"), None).into_response())
}
pub async fn enregistrer_reglage(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, h: HeaderMap, Form(r): Form<Reglage>) -> Resultat {
    let o = Options { ouverte: r.ouverte.is_some(), tarif: r.tarif.is_some(), depot: r.depot.is_some(), conservation: r.conservation.parse().ok().filter(|n| (1..=10).contains(n)).unwrap_or(5), site: r.site.trim().to_string(), reglement_texte: r.reglement_texte.replace('\r', "").trim().chars().take(20000).collect(), reglement: r.reglement.trim().to_string(), fin: r.fin.replace('\r', "").trim().chars().take(1500).collect() };
    if [&o.reglement, &o.site].iter().any(|l| !l.is_empty() && (!l.starts_with("https://") || l.len() > 500 || l.contains(char::is_whitespace))) {
        return Ok(a_corriger(vue_reglage(&o, &documents::adresse(&st, &h, "/inscription"), Some("Les adresses doivent commencer par https://"))));
    }
    let mut tx = st.db.begin().await?;
    sqlx::query("UPDATE reglages SET inscription = $1").bind(Json(&o)).execute(&mut *tx).await?;
    journal::ecrire(&mut tx, Some(u.id), "modification", "association", None, json!({"inscription_en_ligne": o})).await?;
    tx.commit().await?;
    Ok(aller("/demandes?m=formulaire"))
}

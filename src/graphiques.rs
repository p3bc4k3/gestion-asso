//! Graphiques des statistiques : du choix de l'utilisateur aux séries, puis dessin à l'écran (SVG) et en PDF.
use chrono::{Datelike, Months, NaiveDate, NaiveTime};
use maud::{Markup, html};
use serde::{Deserialize, Serialize};

use crate::metier::{JOURS, euros};
use crate::pages::adherents::{Adherent, Contexte};
use crate::pages::paiements::MODES;
use crate::pdf::Document;

type Option_ = (&'static str, &'static str);
pub const MESURES: [(&str, &str, Unite); 8] = [
    ("adherents", "Adhérents", Unite::Nombre),
    ("licences", "Licences validées", Unite::Nombre),
    ("certificats", "Certificats reçus", Unite::Nombre),
    ("complets", "Dossiers complets", Unite::Nombre),
    ("du", "Montant dû", Unite::Euros),
    ("paye", "Montant reçu", Unite::Euros),
    ("reste", "Reste à recevoir", Unite::Euros),
    ("presences", "Moyenne de présents", Unite::Dixieme),
];
const PAR_ADHERENT: [Option_; 6] = [("cours", "Cours"), ("lieu", "Lieu"), ("categorie", "Catégorie d'âge"), ("sexe", "Sexe"), ("grade", "Grade"), ("licence", "Fédération")];
const FORMES: [Option_; 4] = [("barres", "Barres"), ("colonnes", "Colonnes"), ("parts", "Parts du total"), ("courbe", "Courbe")];
/// Au-delà, les couleurs ne se distinguent plus : le reste est regroupé dans « Autres ».
const COULEURS: usize = 8;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Unite {
    Nombre,
    Euros,
    Dixieme,
}
impl Unite {
    pub fn dire(self, v: i64) -> String {
        match self {
            Unite::Nombre => v.to_string(),
            Unite::Euros => euros(v),
            Unite::Dixieme if v % 10 == 0 => (v / 10).to_string(),
            Unite::Dixieme => format!("{},{}", v / 10, v % 10),
        }
    }
    fn base(self) -> i64 {
        match self {
            Unite::Nombre => 1,
            Unite::Euros => 100,
            Unite::Dixieme => 10,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Graphique {
    pub mesure: String,
    pub groupe: String,
    pub detail: String,
    pub forme: String,
}
fn g(mesure: &str, groupe: &str, detail: &str, forme: &str) -> Graphique {
    Graphique { mesure: mesure.into(), groupe: groupe.into(), detail: detail.into(), forme: forme.into() }
}
pub fn depart() -> Vec<Graphique> {
    vec![
        g("adherents", "cours", "sexe", "barres"),
        g("adherents", "lieu", "", "parts"),
        g("paye", "mois", "", "colonnes"),
        g("paye", "mode", "", "parts"),
        g("reste", "cours", "", "barres"),
        g("licences", "licence", "", "barres"),
        g("presences", "creneau", "", "barres"),
        g("adherents", "saison", "", "colonnes"),
    ]
}
fn libelle<'a>(l: &'a [Option_], k: &str) -> &'a str {
    l.iter().find(|x| x.0 == k).map_or("", |x| x.1)
}
impl Graphique {
    pub fn unite(&self) -> Unite {
        MESURES.iter().find(|m| m.0 == self.mesure).map_or(Unite::Nombre, |m| m.2)
    }
    pub fn groupes(&self) -> Vec<Option_> {
        if self.mesure == "presences" {
            return vec![("creneau", "Créneau"), ("cours", "Cours"), ("lieu", "Lieu"), ("mois", "Mois")];
        }
        let mut v = PAR_ADHERENT.to_vec();
        if self.mesure == "paye" {
            v.extend([("mode", "Mode de paiement"), ("mois", "Mois")]);
        }
        v.push(("saison", "Saison"));
        v
    }
    pub fn details(&self) -> Vec<Option_> {
        let mut v = vec![("", "Aucun")];
        if self.mesure != "presences" {
            v.extend(PAR_ADHERENT.iter().filter(|x| ["cours", "lieu", "sexe", "licence"].contains(&x.0) && x.0 != self.groupe));
            if self.mesure == "paye" && self.groupe != "mode" {
                v.push(("mode", "Mode de paiement"));
            }
        }
        v
    }
    fn dans_le_temps(&self) -> bool {
        matches!(self.groupe.as_str(), "mois" | "saison")
    }
    pub fn formes(&self) -> Vec<Option_> {
        FORMES.into_iter().filter(|f| match f.0 {
            "courbe" => self.dans_le_temps(),
            // Une moyenne ne se partage pas, et des saisons ne forment pas un tout.
            "parts" => self.detail.is_empty() && self.mesure != "presences" && !self.dans_le_temps(),
            _ => true,
        }).collect()
    }
    /// Remplace tout choix impossible par le premier possible.
    pub fn valide(mut self) -> Graphique {
        let premier = |v: &str, l: &[Option_]| if l.iter().any(|x| x.0 == v) { v.to_string() } else { l[0].0.to_string() };
        self.mesure = premier(&self.mesure, &MESURES.map(|m| (m.0, m.1)));
        self.groupe = premier(&self.groupe, &self.groupes());
        self.detail = premier(&self.detail, &self.details());
        self.forme = premier(&self.forme, &self.formes());
        self
    }
    pub fn titre(&self) -> String {
        let mesure = MESURES.iter().find(|m| m.0 == self.mesure).map_or("", |m| m.1);
        let par = libelle(&self.groupes(), &self.groupe).to_lowercase();
        let detail = match self.detail.as_str() {
            "" => String::new(),
            d => format!(", détail par {}", libelle(&self.details(), d).to_lowercase()),
        };
        format!("{mesure} par {par}{detail}")
    }
}

// ---- Données ----
pub struct Versement {
    pub adhesion: i64,
    pub mode: String,
    pub le: NaiveDate,
    pub centimes: i64,
}
pub struct Saison {
    pub c: Contexte,
    pub adherents: Vec<Adherent>,
    pub versements: Vec<Versement>,
}
#[derive(sqlx::FromRow)]
pub struct Seance {
    pub creneau_id: i64,
    pub jour: i32,
    pub debut: NaiveTime,
    pub cours: String,
    pub lieu: String,
    pub le: NaiveDate,
    pub n: i64,
}
pub struct Donnees {
    /// De la plus ancienne à la plus récente, déjà filtrées.
    pub saisons: Vec<Saison>,
    pub choisie: usize,
    pub seances: Vec<Seance>,
}
struct Fait<'a> {
    v: i64,
    a: &'a Adherent,
    c: &'a Contexte,
    mode: &'a str,
    le: Option<NaiveDate>,
}
fn nom_mois(d: NaiveDate) -> String {
    let m = ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."];
    m[d.month0() as usize].to_string()
}
fn debut(d: NaiveDate) -> NaiveDate {
    d.with_day(1).unwrap_or(d)
}
fn cle(dim: &str, f: &Fait) -> String {
    let ou = |v: Option<&str>, sinon: &str| v.filter(|x| !x.is_empty()).unwrap_or(sinon).to_string();
    match dim {
        "cours" => ou(f.c.categorie(f.a.naissance).map(|k| k.cours.as_str()), "Sans cours"),
        "categorie" => ou(f.c.categorie(f.a.naissance).map(|k| k.nom.as_str()), "Sans catégorie"),
        "lieu" => ou(f.a.lieu.as_deref(), "Sans lieu"),
        "sexe" => match f.a.sexe.as_str() { "F" => "Féminin", "M" => "Masculin", _ => "Non renseigné" }.into(),
        "grade" => ou(Some(&f.a.grade), "Sans grade"),
        "licence" => ou(f.a.licence.as_deref().or(f.a.federation.as_deref()), "Sans licence"),
        "mode" => libelle(&MODES, f.mode).to_string(),
        "saison" => f.c.saison.clone(),
        "mois" => f.le.map(|d| debut(d).to_string()).unwrap_or_default(),
        _ => String::new(),
    }
}
/// Ordre fixe des valeurs : la couleur d'une série ne dépend jamais des filtres ni des montants.
fn ordre(dim: &str, d: &Donnees) -> Vec<String> {
    let c = &d.saisons[d.choisie].c;
    let s = |l: &[&str], fin: &str| l.iter().copied().chain([fin]).filter(|x| !x.is_empty()).map(String::from).collect::<Vec<_>>();
    match dim {
        "cours" => s(&c.cours(), "Sans cours"),
        "categorie" => s(&c.categories.iter().map(|k| k.nom.as_str()).collect::<Vec<_>>(), "Sans catégorie"),
        "lieu" => s(&c.lieux.iter().map(|k| k.1.as_str()).collect::<Vec<_>>(), "Sans lieu"),
        "sexe" => s(&["Féminin", "Masculin"], "Non renseigné"),
        "grade" => s(&c.grades.iter().map(String::as_str).collect::<Vec<_>>(), "Sans grade"),
        "licence" => { let l = c.licences(); s(&l.iter().map(String::as_str).collect::<Vec<_>>(), "Sans licence") }
        "mode" => s(&MODES.map(|m| m.1), ""),
        "saison" => d.saisons.iter().map(|x| x.c.saison.clone()).collect(),
        _ => vec![],
    }
}
/// Tous les mois entre le premier et le dernier, même vides : un trou se voit.
fn tous_les_mois(l: impl Iterator<Item = NaiveDate>) -> Vec<NaiveDate> {
    let v: Vec<NaiveDate> = l.map(debut).collect();
    let (Some(a), Some(b)) = (v.iter().min(), v.iter().max()) else { return vec![] };
    (0..24).map(|i| *a + Months::new(i)).take_while(|m| m <= b).collect()
}

pub struct Serie {
    pub nom: String,
    pub couleur: usize,
    pub valeurs: Vec<i64>,
}
pub struct Rendu {
    pub titre: String,
    pub forme: String,
    pub unite: Unite,
    pub categories: Vec<String>,
    pub series: Vec<Serie>,
}
impl Rendu {
    fn total(&self, i: usize) -> i64 {
        self.series.iter().map(|s| s.valeurs[i]).sum()
    }
    fn max(&self) -> i64 {
        let courbe = self.forme == "courbe";
        (0..self.categories.len()).map(|i| if courbe { self.series.iter().map(|s| s.valeurs[i]).max().unwrap_or(0) } else { self.total(i) }).max().unwrap_or(0)
    }
    pub fn vide(&self) -> bool {
        self.max() == 0
    }
    fn somme(&self) -> i64 {
        (0..self.categories.len()).map(|i| self.total(i)).sum()
    }
    /// Couleur d'une part : une par catégorie quand le graphique montre un tout.
    fn parts(&self) -> Vec<(usize, &str, i64)> {
        self.categories.iter().enumerate().map(|(i, c)| (i.min(COULEURS - 1), c.as_str(), self.total(i))).filter(|x| x.2 > 0).collect()
    }
}
fn seances(gr: &Graphique, d: &Donnees) -> (Vec<String>, Vec<i64>) {
    let mois = tous_les_mois(d.seances.iter().map(|s| s.le));
    let nom = |s: &Seance| match gr.groupe.as_str() {
        "creneau" => format!("{} {}, {}", JOURS[s.jour as usize - 1], s.debut.format("%Hh%M"), if s.cours.is_empty() { "tous les cours" } else { &s.cours }),
        "cours" => if s.cours.is_empty() { "Tous les cours".into() } else { s.cours.clone() },
        "lieu" => s.lieu.clone(),
        _ => debut(s.le).to_string(),
    };
    let mut l: Vec<(i64, String)> = d.seances.iter().map(|s| ((s.jour as i64) * 10_000_000 + s.creneau_id, nom(s))).collect();
    l.sort();
    let mut cles: Vec<String> = vec![];
    for (_, n) in l {
        if !cles.contains(&n) {
            cles.push(n);
        }
    }
    if gr.groupe == "mois" {
        cles = mois.iter().map(|m| m.to_string()).collect();
    }
    let v = cles.iter().map(|k| {
        let (t, n) = d.seances.iter().filter(|s| nom(s) == *k).fold((0, 0), |x, s| (x.0 + s.n, x.1 + 1));
        if n > 0 { (t * 10 + n / 2) / n } else { 0 }
    }).collect();
    (if gr.groupe == "mois" { mois.into_iter().map(nom_mois).collect() } else { cles }, v)
}
pub fn calculer(gr: &Graphique, d: &Donnees) -> Rendu {
    let base = |categories, series| Rendu { titre: gr.titre(), forme: gr.forme.clone(), unite: gr.unite(), categories, series };
    if gr.mesure == "presences" {
        let (c, v) = seances(gr, d);
        return base(c, vec![Serie { nom: "Présents".into(), couleur: 0, valeurs: v }]);
    }
    let versements = gr.mesure == "paye" && [gr.groupe.as_str(), gr.detail.as_str()].iter().any(|x| matches!(*x, "mode" | "mois"));
    let mut faits: Vec<Fait> = vec![];
    for (i, s) in d.saisons.iter().enumerate() {
        if i != d.choisie && gr.groupe != "saison" {
            continue;
        }
        if versements {
            faits.extend(s.versements.iter().filter_map(|x| s.adherents.iter().find(|a| a.adhesion_id == Some(x.adhesion)).map(|a| Fait { v: x.centimes, a, c: &s.c, mode: &x.mode, le: Some(x.le) })));
        } else {
            faits.extend(s.adherents.iter().map(|a| Fait {
                v: match gr.mesure.as_str() {
                    "licences" => a.licence.is_some() as i64,
                    "certificats" => a.doc_type.is_some() as i64,
                    "complets" => a.complet() as i64,
                    "du" => a.du,
                    "paye" => a.paye,
                    "reste" => a.reste().max(0),
                    _ => 1,
                },
                a, c: &s.c, mode: "", le: None,
            }));
        }
    }
    let mois = tous_les_mois(faits.iter().filter_map(|f| f.le));
    let mut cles = if gr.groupe == "mois" { mois.iter().map(|m| m.to_string()).collect() } else { ordre(&gr.groupe, d) };
    // Une valeur d'une ancienne saison, absente des réglages d'aujourd'hui, n'est jamais perdue.
    for f in &faits {
        let k = cle(&gr.groupe, f);
        if !cles.contains(&k) {
            cles.push(k);
        }
    }
    if !gr.dans_le_temps() {
        cles.retain(|k| faits.iter().any(|f| f.v != 0 && cle(&gr.groupe, f) == *k));
    }
    if gr.forme == "parts" && cles.len() > COULEURS {
        cles.truncate(COULEURS - 1);
        cles.push("Autres".into());
    }
    let mut noms = if gr.detail.is_empty() { vec![String::new()] } else { ordre(&gr.detail, d) };
    for f in &faits {
        let k = cle(&gr.detail, f);
        if !noms.contains(&k) {
            noms.push(k);
        }
    }
    let trop = noms.len() > COULEURS;
    if trop {
        noms.truncate(COULEURS - 1);
        noms.push("Autres".into());
    }
    let place = |l: &[String], k: String| l.iter().position(|x| *x == k).unwrap_or(l.len() - 1);
    let mut series: Vec<Serie> = noms.iter().enumerate().map(|(i, n)| Serie { nom: n.clone(), couleur: i, valeurs: vec![0; cles.len()] }).collect();
    if !cles.is_empty() {
        for f in &faits {
            if f.v != 0 {
                series[place(&noms, cle(&gr.detail, f))].valeurs[place(&cles, cle(&gr.groupe, f))] += f.v;
            }
        }
    }
    if !gr.detail.is_empty() {
        series.retain(|s| s.valeurs.iter().any(|v| *v != 0));
    }
    base(if gr.groupe == "mois" { mois.into_iter().map(nom_mois).collect() } else { cles }, series)
}

// ---- Échelle ----
/// Graduations rondes : pas et maximum, dans l'unité de la mesure.
fn echelle(max: i64, u: Unite) -> (i64, i64) {
    let mut pas = 1i64;
    let cible = (max as f64 / u.base() as f64 / 3.0).max(0.0);
    while (pas as f64) < cible {
        pas = match pas.to_string().as_bytes()[0] {
            b'1' => pas * 2,
            b'2' => pas / 2 * 5,
            _ => pas * 2,
        };
    }
    let pas = pas * u.base();
    (pas, (max.max(1) as u64).div_ceil(pas as u64) as i64 * pas)
}
fn court(t: &str, n: usize) -> String {
    if t.chars().count() <= n { t.to_string() } else { t.chars().take(n.saturating_sub(1)).collect::<String>() + "…" }
}
fn pourcent(a: i64, b: i64) -> String {
    if b > 0 { format!("{} %", (a * 100 + b / 2) / b) } else { "0 %".into() }
}

// ---- Écran ----
fn pc(x: f64) -> String {
    format!("{x:.2}%")
}
fn bulle(r: &Rendu, i: usize) -> String {
    let mut l = vec![r.categories[i].clone()];
    if r.series.len() > 1 {
        l.extend(r.series.iter().filter(|s| s.valeurs[i] != 0).map(|s| format!("{} : {}", s.nom, r.unite.dire(s.valeurs[i]))));
        if r.forme != "courbe" || r.series.len() > 1 {
            l.push(format!("Total : {}", r.unite.dire(r.total(i))));
        }
    } else {
        l.push(r.unite.dire(r.total(i)));
    }
    l.join("\n")
}
fn legende(r: &Rendu) -> Markup {
    html! { @if r.series.len() > 1 { ul.lgd { @for s in &r.series { li { svg.cl viewBox="0 0 12 12" aria-hidden="true" { rect class={"c" (s.couleur)} width="12" height="12" rx="3"; } (s.nom) } } } } }
}
#[allow(clippy::let_unit_value)] // avancée de la position dans le gabarit
fn barres(r: &Rendu) -> Markup {
    let max = r.max().max(1) as f64;
    html! {
        @for i in 0..r.categories.len() {
            div.bh tabindex="0" data-bulle=(bulle(r, i)) {
                p { span { (r.categories[i]) } span.num { (r.unite.dire(r.total(i))) } }
                svg width="100%" height="12" aria-hidden="true" {
                    @let fin = r.series.iter().rposition(|s| s.valeurs[i] > 0);
                    @let mut x = 0.0;
                    @for (j, s) in r.series.iter().enumerate() {
                        @let w = s.valeurs[i].max(0) as f64 / max * 100.0;
                        @if w > 0.0 {
                            // Bout arrondi côté valeur, droit côté origine.
                            rect class={"c" (s.couleur)} x=(pc(x)) width=(pc(w)) height="12" rx=[(Some(j) == fin).then_some("4")] {}
                            @if Some(j) == fin && w > 3.0 { rect class={"c" (s.couleur)} x=(pc(x)) width="6" height="12" {} }
                            @if x > 0.0 { rect.fond x=(pc(x)) width="2" height="12" {} }
                        }
                        @let _ = { x += w; };
                    }
                }
            }
        }
    }
}
const H: f64 = 170.0;
fn cadre_vertical(r: &Rendu, contenu: impl Fn(f64) -> Markup) -> Markup {
    let (pas, haut) = echelle(r.max(), r.unite);
    let n = r.categories.len().max(1);
    let y = |v: i64| 8.0 + H * (1.0 - v as f64 / haut as f64);
    let saut = n.div_ceil(7);
    html! {
        div.plan {
            svg width="100%" height="206" role="img" aria-label=(r.titre) {
                @for k in 0..=(haut / pas) { line.grille x1="0" x2="100%" y1=(y(k * pas)) y2=(y(k * pas)) {} }
                (contenu(haut as f64))
                @for (i, c) in r.categories.iter().enumerate() { @if i % saut == 0 { text.ax x=(pc((i as f64 + 0.5) / n as f64 * 100.0)) y="200" text-anchor="middle" { (court(c, (42 / n).max(5) * saut)) } } }
                @for i in 0..n { @if i < r.categories.len() { rect.vise x=(pc(i as f64 / n as f64 * 100.0)) y="0" width=(pc(100.0 / n as f64)) height="206" tabindex="0" data-bulle=(bulle(r, i)) aria-label=(bulle(r, i).replace('\n', ", ")) {} } }
            }
            svg.ech width="58" height="206" aria-hidden="true" { @for k in 0..=(haut / pas) { text.ax x="8" y=(y(k * pas) + 4.0) { (r.unite.dire(k * pas)) } } }
        }
    }
}
#[allow(clippy::let_unit_value)] // avancée de la position dans le gabarit
fn colonnes(r: &Rendu) -> Markup {
    let n = r.categories.len().max(1);
    let l = if n > 8 { 16 } else { 24 };
    cadre_vertical(r, |haut| html! {
        @for i in 0..r.categories.len() {
            @let x = pc((i as f64 + 0.5) / n as f64 * 100.0);
            @let mut y = 8.0 + H;
            @let fin = r.series.iter().rposition(|s| s.valeurs[i] > 0);
            g transform=(format!("translate(-{} 0)", l / 2)) {
                @for (j, s) in r.series.iter().enumerate() {
                    @let h = s.valeurs[i].max(0) as f64 / haut * H;
                    @if h > 0.0 {
                        @let _ = { y -= h; };
                        rect class={"c" (s.couleur)} x=(x) y=(y) width=(l) height=(h) rx=[(Some(j) == fin).then_some("4")] {}
                        @if Some(j) == fin && h > 6.0 { rect class={"c" (s.couleur)} x=(x) y=(y + h - 5.0) width=(l) height="5" {} }
                        @if j > 0 && y + h < 8.0 + H - 0.5 { rect.fond x=(x) y=(y + h - 1.0) width=(l) height="2" {} }
                    }
                }
            }
            @if n <= 6 && r.total(i) > 0 { text.val x=(x) y=(y - 6.0) text-anchor="middle" { (r.unite.dire(r.total(i))) } }
        }
    })
}
fn courbe(r: &Rendu) -> Markup {
    let n = r.categories.len().max(1);
    let x = move |i: usize| (i as f64 + 0.5) / n as f64 * 100.0;
    cadre_vertical(r, |haut| html! {
        @for s in &r.series {
            @let y = |v: i64| 8.0 + H * (1.0 - v as f64 / haut);
            svg x="0" y="0" width="100%" height="206" viewBox="0 0 100 206" preserveAspectRatio="none" { polyline class={"l" (s.couleur)} vector-effect="non-scaling-stroke" points=(s.valeurs.iter().enumerate().map(|(i, v)| format!("{:.2},{:.2}", x(i), y(*v))).collect::<Vec<_>>().join(" ")) {} }
            @for (i, v) in s.valeurs.iter().enumerate() { circle class={"c" (s.couleur) " pt"} cx=(pc(x(i))) cy=(y(*v)) r="4" {} }
        }
    })
}
#[allow(clippy::let_unit_value)] // avancée de la position dans le gabarit
fn parts(r: &Rendu) -> Markup {
    let total = r.somme().max(1);
    let l = r.parts();
    html! {
        svg.tt width="100%" height="28" role="img" aria-label=(r.titre) {
            @let mut x = 0.0;
            @for (c, nom, v) in &l {
                @let w = *v as f64 / total as f64 * 100.0;
                rect class={"c" (c)} x=(pc(x)) width=(pc(w)) height="28" tabindex="0" data-bulle={(nom) "\n" (r.unite.dire(*v)) " (" (pourcent(*v, total)) ")"} {}
                @if x > 0.0 { rect.fond x=(pc(x)) width="2" height="28" {} }
                @let _ = { x += w; };
            }
        }
        ul.parts { @for (c, nom, v) in &l { li { svg.cl viewBox="0 0 12 12" aria-hidden="true" { rect class={"c" (c)} width="12" height="12" rx="3"; } span { (nom) } b.num { (r.unite.dire(*v)) } small.num { (pourcent(*v, total)) } } } }
    }
}
/// Le dessin, sa légende et ses chiffres en tableau.
pub fn dessiner(r: &Rendu) -> Markup {
    if r.vide() {
        return html! { p.empty { "Rien à montrer pour l'instant" } };
    }
    html! {
        (legende(r))
        @match r.forme.as_str() { "parts" => (parts(r)), "colonnes" => (colonnes(r)), "courbe" => (courbe(r)), _ => (barres(r)) }
        details.chiffres { summary { "Voir les chiffres" }
            div.large { table {
                thead { tr { th { "" } @for s in &r.series { @if r.series.len() > 1 { th { (s.nom) } } } th { @if r.series.len() > 1 { "Total" } @else { "Valeur" } } } }
                tbody { @for (i, c) in r.categories.iter().enumerate() { tr { th { (c) } @if r.series.len() > 1 { @for s in &r.series { td { (r.unite.dire(s.valeurs[i])) } } } td { (r.unite.dire(r.total(i))) } } } }
            } }
        }
    }
}

// ---- PDF ----
type Rvb = [f32; 3];
const fn rvb(c: u32) -> Rvb {
    [(c >> 16 & 255) as f32 / 255.0, (c >> 8 & 255) as f32 / 255.0, (c & 255) as f32 / 255.0]
}
const TEINTES: [Rvb; COULEURS] = [rvb(0x257de0), rvb(0xf47230), rvb(0x00b894), rvb(0xf2a600), rvb(0xee7fac), rvb(0x008a17), rvb(0x6a4ce2), rvb(0xec4647)];
const ENCRE: Rvb = rvb(0x1d1d1f);
const GRIS: Rvb = rvb(0x6e6e73);
const FILET: Rvb = rvb(0xe0e0e5);
const BLANC: Rvb = [1.0, 1.0, 1.0];
const HAUTEUR_PLAN: f32 = 120.0;

fn lignes_legende(d: &Document, r: &Rendu, l: f32) -> Vec<Vec<usize>> {
    if r.series.len() < 2 {
        return vec![];
    }
    let mut v: Vec<Vec<usize>> = vec![vec![]];
    let mut x = 0.0;
    for (i, s) in r.series.iter().enumerate() {
        let w = d.largeur(&s.nom, 8.0) + 22.0;
        if x + w > l && x > 0.0 {
            v.push(vec![]);
            x = 0.0;
        }
        v.last_mut().expect("une ligne au moins").push(i);
        x += w;
    }
    v
}
/// Hauteur du graphique pour une colonne de largeur `l`.
pub fn hauteur(d: &Document, r: &Rendu, l: f32) -> f32 {
    let titre = d.lignes(&r.titre, 11.0, l * 0.94).len() as f32 * 14.0 + 8.0;
    let corps = if r.vide() { 20.0 } else {
        lignes_legende(d, r, l).len() as f32 * 13.0 + match r.forme.as_str() {
            "parts" => 30.0 + r.parts().len() as f32 * 14.0,
            "colonnes" | "courbe" => HAUTEUR_PLAN + 38.0,
            _ => r.categories.len() as f32 * 26.0,
        }
    };
    titre + corps + 22.0 + if r.series.len() > 1 { 5.0 } else { 0.0 }
}
/// Dessine à partir du coin haut gauche.
pub fn imprimer(d: &mut Document, r: &Rendu, x: f32, haut: f32, l: f32) {
    let mut y = haut - 10.0;
    for t in d.lignes(&r.titre, 11.0, l * 0.94) {
        d.texte(x, y, &t, 11.0, true, ENCRE);
        y -= 14.0;
    }
    y -= 4.0;
    if r.vide() {
        d.texte(x, y, "Rien à montrer pour l'instant", 9.0, false, GRIS);
        return;
    }
    for ligne in lignes_legende(d, r, l) {
        let mut a = x;
        for i in ligne {
            let s = &r.series[i];
            d.rectangle(a, y - 0.5, 7.0, 7.0, TEINTES[s.couleur]);
            d.texte(a + 11.0, y, &s.nom, 8.0, false, GRIS);
            a += d.largeur(&s.nom, 8.0) + 22.0;
        }
        y -= 13.0;
    }
    if r.series.len() > 1 {
        y -= 5.0;
    }
    match r.forme.as_str() {
        "parts" => {
            let total = r.somme().max(1) as f32;
            let mut a = x;
            for (c, _, v) in r.parts() {
                let w = v as f32 / total * l;
                d.rectangle(a, y - 10.0, w, 16.0, TEINTES[c]);
                if a > x {
                    d.rectangle(a, y - 10.0, 1.2, 16.0, BLANC);
                }
                a += w;
            }
            y -= 26.0;
            for (c, nom, v) in r.parts() {
                d.rectangle(x, y - 0.5, 7.0, 7.0, TEINTES[c]);
                let nom = d.couper_a(nom, 9.0, l - 115.0);
                d.texte(x + 12.0, y, &nom, 9.0, false, ENCRE);
                d.texte_droite(x + l - 34.0, y, &r.unite.dire(v), 9.0, true, ENCRE);
                d.texte_droite(x + l, y, &pourcent(v, total as i64), 9.0, false, GRIS);
                y -= 14.0;
            }
        }
        "colonnes" | "courbe" => {
            let (pas, max) = echelle(r.max(), r.unite);
            let g = (0..=max / pas).map(|k| d.largeur(&r.unite.dire(k * pas), 7.5)).fold(0.0, f32::max) + 8.0;
            let (l, n) = (l - g, r.categories.len().max(1));
            let bas = y - HAUTEUR_PLAN - 6.0;
            let h = |v: i64| v as f32 / max as f32 * HAUTEUR_PLAN;
            for k in 0..=max / pas {
                d.ligne(x, bas + h(k * pas), x + l, bas + h(k * pas), 0.5, FILET);
                d.texte_droite(x + l + g, bas + h(k * pas) - 2.5, &r.unite.dire(k * pas), 7.5, false, GRIS);
            }
            let centre = |i: usize| x + (i as f32 + 0.5) / n as f32 * l;
            let large = (l / n as f32 * 0.6).min(18.0);
            if r.forme == "courbe" {
                for s in &r.series {
                    let p: Vec<(f32, f32)> = s.valeurs.iter().enumerate().map(|(i, v)| (centre(i), bas + h(*v))).collect();
                    d.chemin(&p, 1.5, TEINTES[s.couleur]);
                    for (a, b) in p {
                        d.disque(a, b, 3.4, BLANC);
                        d.disque(a, b, 2.4, TEINTES[s.couleur]);
                    }
                }
            } else {
                for i in 0..r.categories.len() {
                    let mut b = bas;
                    for s in &r.series {
                        let v = h(s.valeurs[i].max(0));
                        if v > 0.0 {
                            d.rectangle(centre(i) - large / 2.0, b, large, v, TEINTES[s.couleur]);
                            if b > bas {
                                d.rectangle(centre(i) - large / 2.0, b, large, 1.0, BLANC);
                            }
                            b += v;
                        }
                    }
                }
            }
            // Pas de survol sur le papier : chaque colonne porte sa valeur si elle tient.
            let tient = (0..n.min(r.categories.len())).all(|i| d.largeur(&r.unite.dire(r.total(i)), 7.0) < l / n as f32 - 2.0);
            let saut = n.div_ceil(8);
            for (i, c) in r.categories.iter().enumerate() {
                if tient && r.total(i) > 0 && (r.forme == "colonnes" || r.series.len() == 1) {
                    d.texte_centre(centre(i), bas + h(r.total(i)) + 5.0, &r.unite.dire(r.total(i)), 7.0, true, ENCRE);
                }
                if i % saut == 0 {
                    let t = d.couper_a(c, 7.5, l / n as f32 * saut as f32 - 3.0);
                    d.texte_centre(centre(i), bas - 11.0, &t, 7.5, false, GRIS);
                }
            }
        }
        _ => {
            let max = r.max().max(1) as f32;
            for (i, c) in r.categories.iter().enumerate() {
                let v = r.unite.dire(r.total(i));
                let place = l - d.largeur(&v, 9.0) - 14.0;
                let nom = d.couper_a(c, 9.0, place);
                d.texte(x, y, &nom, 9.0, false, ENCRE);
                d.texte_droite(x + l, y, &v, 9.0, true, ENCRE);
                let mut a = x;
                for s in &r.series {
                    let w = s.valeurs[i].max(0) as f32 / max * l;
                    if w > 0.0 {
                        d.rectangle(a, y - 11.0, w, 7.0, TEINTES[s.couleur]);
                        if a > x {
                            d.rectangle(a, y - 11.0, 1.2, 7.0, BLANC);
                        }
                        a += w;
                    }
                }
                y -= 26.0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn choix_impossibles_corriges() {
        let x = g("presences", "mode", "sexe", "parts").valide();
        assert_eq!(x, g("presences", "creneau", "", "barres"));
        assert_eq!(g("adherents", "cours", "cours", "courbe").valide(), g("adherents", "cours", "", "barres"));
        assert_eq!(g("pirate", "", "", "").valide().mesure, "adherents");
        for m in depart() {
            assert_eq!(m.clone().valide(), m, "modèle de départ");
        }
        // Toutes les combinaisons proposées sont acceptées telles quelles.
        for m in MESURES {
            for gr in g(m.0, "", "", "").groupes() {
                for de in g(m.0, gr.0, "", "").details() {
                    for f in g(m.0, gr.0, de.0, "").formes() {
                        let x = g(m.0, gr.0, de.0, f.0);
                        assert_eq!(x.clone().valide(), x);
                    }
                }
            }
        }
    }
    #[test]
    fn graduations_rondes() {
        assert_eq!(echelle(12, Unite::Nombre), (5, 15));
        assert_eq!(echelle(1, Unite::Nombre), (1, 1));
        assert_eq!(echelle(0, Unite::Euros), (100, 100));
        assert_eq!(echelle(108500, Unite::Euros), (50000, 150000));
        assert_eq!(echelle(125, Unite::Dixieme), (50, 150));
    }
}

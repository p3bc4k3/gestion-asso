//! Règles de calcul, sans base de données ni interface.
use chrono::{Datelike, NaiveDate};

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct Tarif {
    pub base: i64,
    pub reduit: i64,
    pub fratrie: i64,
    pub pass: i64,
    pub plancher: i64,
    pub cumul_fratrie: bool,
}

/// Ce qui fait varier la cotisation d'une personne.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Situation {
    /// Libellé de la réduction (catégorie ou grade), si la personne y a droit.
    pub reduit: Option<String>,
    pub fratrie: bool,
    pub pass: bool,
}

/// Détail de la cotisation. Le total n'est jamais sous le plancher.
pub fn lignes_cotisation(t: &Tarif, s: &Situation) -> Vec<(String, i64)> {
    let mut l = vec![("Cotisation".to_string(), t.base)];
    if let Some(r) = &s.reduit {
        l.push((format!("Réduction {r}"), t.reduit));
    }
    if s.fratrie && (t.cumul_fratrie || (s.reduit.is_none() && !s.pass)) {
        l.push(("Remise fratrie".into(), t.fratrie));
    }
    if s.pass {
        l.push(("Pass'Sport".into(), t.pass));
    }
    let total: i64 = l.iter().map(|x| x.1).sum();
    if total < t.plancher {
        l.push(("Ajustement au minimum".into(), t.plancher - total));
    }
    l.retain(|x| x.1 != 0 || x.0 == "Cotisation");
    l
}

/// Prix de la licence, à part : le minimum de cotisation ne la concerne pas.
pub fn lignes_licence(federation: &str, prix: i64, offerte: bool) -> Vec<(String, i64)> {
    if federation.is_empty() || prix == 0 {
        return vec![];
    }
    let nom = if federation == "Licence" { "Licence".to_string() } else { format!("Licence {federation}") };
    let mut l = vec![(nom, prix)];
    if offerte {
        l.push(("Licence offerte".into(), -prix));
    }
    l
}

/// Partage un montant au prorata de ce qui reste dû à chacun, au centime près.
/// Personne ne reçoit plus que son reste. Le montant ne doit pas dépasser le total des restes.
pub fn repartir(montant: i64, restes: &[i64]) -> Vec<i64> {
    let total: i64 = restes.iter().sum();
    if total <= 0 {
        return vec![0; restes.len()];
    }
    let mut parts: Vec<i64> = restes.iter().map(|r| (montant as i128 * *r as i128 / total as i128) as i64).collect();
    let mut manque = montant - parts.iter().sum::<i64>();
    for (p, r) in parts.iter_mut().zip(restes) {
        if manque > 0 && *p < *r {
            *p += 1;
            manque -= 1;
        }
    }
    parts
}

/// « 100 € en 3 » : 33,34 + 33,33 + 33,33.
pub fn partager(montant: i64, n: i64) -> Vec<i64> {
    (0..n).map(|i| montant / n + (i < montant % n) as i64).collect()
}

pub fn mois(d: NaiveDate) -> String {
    let m = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
    format!("{} {}", m[d.month0() as usize], d.year())
}
pub const JOURS: [&str; 7] = ["Lundi", "Mardi", "Mercredi", "Jeudi", "Vendredi", "Samedi", "Dimanche"];

/// Âge retenu pour la catégorie : année de la saison moins année de naissance.
pub fn age_saison(annee: i32, naissance: NaiveDate) -> i32 {
    annee - naissance.year()
}

pub fn age(aujourdhui: NaiveDate, naissance: NaiveDate) -> i32 {
    let avant = (aujourdhui.month(), aujourdhui.day()) < (naissance.month(), naissance.day());
    aujourdhui.year() - naissance.year() - avant as i32
}

pub fn euros(c: i64) -> String {
    let signe = if c < 0 { "-" } else { "" };
    let c = c.unsigned_abs();
    let mut e = (c / 100).to_string();
    let mut i = e.len();
    while i > 3 {
        i -= 3;
        e.insert(i, '\u{202f}');
    }
    match c % 100 {
        0 => format!("{signe}{e}\u{a0}€"),
        r => format!("{signe}{e},{r:02}\u{a0}€"),
    }
}

/// Toujours avec les centimes, comme sur une facture : « 215,00 € ».
pub fn euros_facture(c: i64) -> String {
    let t = euros(c);
    if c % 100 == 0 { t.replace('\u{a0}', ",00\u{a0}") } else { t }
}

/// « 12 », « 12,5 » ou « 12.50 » en centimes.
pub fn centimes(s: &str) -> Option<i64> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect::<String>().replace(',', ".");
    let (e, d) = s.split_once('.').unwrap_or((&s, "0"));
    let chiffres = |x: &str| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit());
    if !chiffres(e) || !chiffres(d) || d.len() > 2 || e.len() > 9 {
        return None;
    }
    let d: i64 = d.parse::<i64>().ok()? * if d.len() == 1 { 10 } else { 1 };
    Some(e.parse::<i64>().ok()? * 100 + d)
}

/// Minuscules sans accents, pour chercher et trier.
pub fn normaliser(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .flat_map(|c| -> Vec<char> {
            match c {
                'à' | 'â' | 'ä' | 'á' | 'ã' | 'å' => vec!['a'],
                'ç' => vec!['c'],
                'é' | 'è' | 'ê' | 'ë' => vec!['e'],
                'î' | 'ï' | 'í' | 'ì' => vec!['i'],
                'ñ' => vec!['n'],
                'ô' | 'ö' | 'ó' | 'ò' | 'õ' => vec!['o'],
                'û' | 'ü' | 'ù' | 'ú' => vec!['u'],
                'ÿ' | 'ý' => vec!['y'],
                'œ' => vec!['o', 'e'],
                'æ' => vec!['a', 'e'],
                '\'' | '’' | '-' => vec![' '],
                // Accents écrits en caractères séparés (saisie macOS).
                '\u{300}'..='\u{36f}' => vec![],
                c => vec![c],
            }
        })
        .collect()
}

/// Tous les mots cherchés sont présents.
pub fn trouve(recherche: &str, texte: &str) -> bool {
    let t = normaliser(texte);
    normaliser(recherche).split_whitespace().all(|m| t.contains(m))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn t() -> Tarif {
        Tarif { base: 21500, reduit: -3500, fratrie: -1500, pass: -5000, plancher: 0, cumul_fratrie: true }
    }
    fn total(t: &Tarif, s: &Situation) -> i64 {
        lignes_cotisation(t, s).iter().map(|l| l.1).sum()
    }
    fn s(r: bool, f: bool, p: bool) -> Situation {
        Situation { reduit: r.then(|| "Éveil".into()), fratrie: f, pass: p }
    }

    #[test]
    fn cotisation_cumulable() {
        assert_eq!(total(&t(), &s(false, false, false)), 21500);
        assert_eq!(total(&t(), &s(true, false, false)), 18000);
        assert_eq!(total(&t(), &s(true, true, false)), 16500);
        assert_eq!(total(&t(), &s(true, true, true)), 11500);
    }
    #[test]
    fn fratrie_non_cumulable() {
        let t = Tarif { cumul_fratrie: false, ..t() };
        assert_eq!(total(&t, &s(false, true, false)), 20000);
        assert_eq!(total(&t, &s(true, true, false)), 18000);
        assert_eq!(total(&t, &s(false, true, true)), 16500);
    }
    #[test]
    fn jamais_sous_le_plancher() {
        let t = Tarif { base: 6000, plancher: 1000, ..t() };
        assert_eq!(total(&t, &s(true, true, true)), 1000);
    }
    #[test]
    fn licences() {
        let t = |l: Vec<(String, i64)>| l.iter().map(|x| x.1).sum::<i64>();
        assert_eq!(t(lignes_licence("FFJDA", 4100, false)), 4100);
        assert_eq!(t(lignes_licence("FFJDA", 4100, true)), 0);
        assert_eq!(lignes_licence("FFJDA", 4100, true).len(), 2, "la remise reste visible");
        assert!(lignes_licence("", 4100, false).is_empty() && lignes_licence("FFCO", 0, true).is_empty());
    }
    #[test]
    fn repartition_au_centime() {
        assert_eq!(repartir(10000, &[18000, 16500]), [5218, 4782]);
        for (m, r) in [(1, vec![5, 5, 5]), (100, vec![33, 33, 34]), (99, vec![33, 33, 34]), (7, vec![0, 1, 9]), (12345, vec![9999, 1, 4000])] {
            let p = repartir(m, &r);
            assert_eq!(p.iter().sum::<i64>(), m);
            assert!(p.iter().zip(&r).all(|(p, r)| p <= r && *p >= 0), "{p:?} {r:?}");
        }
        assert_eq!(partager(10000, 3), [3334, 3333, 3333]);
    }
    #[test]
    fn ages() {
        let d = |a, m, j| NaiveDate::from_ymd_opt(a, m, j).unwrap();
        assert_eq!(age(d(2026, 12, 23), d(2015, 12, 24)), 10);
        assert_eq!(age(d(2026, 12, 23), d(2015, 12, 23)), 11);
        assert_eq!(age(d(2027, 2, 28), d(2016, 2, 29)), 10);
        assert_eq!(age_saison(2026, d(2015, 12, 31)), 11);
    }
    #[test]
    fn montants() {
        for (a, b) in [("12", 1200), ("12,5", 1250), ("12.05", 1205), ("1 234,56", 123456), ("0", 0)] {
            assert_eq!(centimes(a), Some(b), "{a}");
        }
        for a in ["", "-5", "12,345", "abc", "1,2,3", "1e3", ","] {
            assert_eq!(centimes(a), None, "{a}");
        }
        assert_eq!(euros(123456), "1\u{202f}234,56\u{a0}€");
        assert_eq!(euros(-1500), "-15\u{a0}€");
    }
    #[test]
    fn recherche_tolerante() {
        assert!(trouve("lea dup", "Léa Dupont"));
        assert!(trouve("dupont LEA", "Le\u{301}a Dupont"));
        assert!(trouve("d'arc", "Jeanne D’Arc"));
        assert!(trouve("", "x"));
        assert!(!trouve("lea martin", "Léa Dupont"));
    }
}

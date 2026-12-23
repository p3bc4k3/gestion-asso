//! Petit générateur de PDF : du texte et des traits sur des pages A4, avec les polices de base du format.
use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref, Str};

pub const GAUCHE: f32 = 50.0;
pub const DROITE: f32 = 545.0;
const HAUT: f32 = 790.0;
const BAS: f32 = 70.0;

/// Largeurs de Helvetica pour les caractères 32 à 126, en millièmes de corps.
const LARGEURS: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722,
    667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];
fn largeur(t: &str, corps: f32) -> f32 {
    t.chars()
        .map(|c| match c {
            ' '..='~' => LARGEURS[c as usize - 32],
            '\u{a0}' | '\u{202f}' => 278,
            c if c.is_uppercase() => 722,
            _ => 556,
        } as f32)
        .sum::<f32>()
        * corps
        / 1000.0
}
/// Codage attendu par les polices de base. Un caractère absent devient « ? ».
fn coder(t: &str) -> Vec<u8> {
    t.chars()
        .map(|c| match c {
            ' '..='~' => c as u8,
            '\u{202f}' | '\u{2009}' => 0xa0,
            '\u{a0}'..='\u{ff}' => c as u32 as u8,
            '€' => 0x80,
            '…' => 0x85,
            'Œ' => 0x8c,
            '‘' => 0x91,
            '’' => 0x92,
            '“' => 0x93,
            '”' => 0x94,
            '–' => 0x96,
            '—' => 0x97,
            'œ' => 0x9c,
            'Ÿ' => 0x9f,
            _ => b'?',
        })
        .collect()
}
fn couper(t: &str, corps: f32, max: f32) -> Vec<String> {
    let mut l = vec![String::new()];
    for mot in t.split(' ') {
        // Un mot plus long que la ligne est coupé lettre par lettre.
        let mut mot = mot.to_string();
        while largeur(&mot, corps) > max {
            let n = (1..mot.chars().count()).rev().find(|n| largeur(&mot.chars().take(*n).collect::<String>(), corps) <= max).unwrap_or(1);
            l.push(mot.chars().take(n).collect());
            mot = mot.chars().skip(n).collect();
        }
        let essai = if l[l.len() - 1].is_empty() { mot.clone() } else { format!("{} {mot}", l[l.len() - 1]) };
        if largeur(&essai, corps) <= max { *l.last_mut().unwrap_or(&mut String::new()) = essai } else { l.push(mot) }
    }
    l.retain(|x| !x.is_empty());
    l
}

pub struct Document {
    pages: Vec<Content>,
    pub y: f32,
}
impl Default for Document {
    fn default() -> Self {
        Document { pages: vec![Content::new()], y: HAUT }
    }
}
impl Document {
    fn page(&mut self) -> &mut Content {
        let n = self.pages.len() - 1;
        &mut self.pages[n]
    }
    /// Passe à la page suivante s'il ne reste pas la hauteur demandée.
    pub fn place(&mut self, hauteur: f32) {
        if self.y - hauteur < BAS {
            self.pages.push(Content::new());
            self.y = HAUT;
        }
    }
    pub fn ecrire(&mut self, x: f32, t: &str, corps: f32, gras: bool) {
        let y = self.y;
        let c = self.page();
        c.begin_text();
        c.set_font(Name(if gras { b"G" } else { b"N" }), corps);
        c.next_line(x, y);
        c.show(Str(&coder(t)));
        c.end_text();
    }
    /// Les montants, tous en chiffres, ont la même largeur en gras et en normal.
    pub fn a_droite(&mut self, t: &str, corps: f32, gras: bool) {
        self.ecrire(DROITE - largeur(t, corps), t, corps, gras);
    }
    /// Texte sur autant de lignes qu'il faut ; descend d'autant.
    pub fn bloc(&mut self, x: f32, max: f32, t: &str, corps: f32, gras: bool) {
        for p in t.lines() {
            for l in couper(p, corps, max) {
                self.place(corps * 1.4);
                self.ecrire(x, &l, corps, gras);
                self.y -= corps * 1.4;
            }
        }
    }
    pub fn trait_(&mut self, epaisseur: f32) {
        let y = self.y;
        let c = self.page();
        c.set_line_width(epaisseur);
        c.move_to(GAUCHE, y);
        c.line_to(DROITE, y);
        c.stroke();
    }
    pub fn finir(self, titre: &str) -> Vec<u8> {
        let mut pdf = Pdf::new();
        let r = |i: usize| Ref::new(i as i32);
        let n = self.pages.len();
        pdf.catalog(r(1)).pages(r(2));
        pdf.pages(r(2)).kids((0..n).map(|i| r(10 + 2 * i))).count(n as i32);
        for (i, nom) in [(3, "Helvetica"), (4, "Helvetica-Bold")] {
            pdf.type1_font(r(i)).base_font(Name(nom.as_bytes())).encoding_predefined(Name(b"WinAnsiEncoding"));
        }
        pdf.document_info(r(5)).title(pdf_writer::TextStr(titre));
        for (i, mut c) in self.pages.into_iter().enumerate() {
            if n > 1 {
                c.begin_text();
                c.set_font(Name(b"N"), 9.0);
                c.next_line(500.0, 40.0);
                c.show(Str(format!("{} / {n}", i + 1).as_bytes()));
                c.end_text();
            }
            let mut p = pdf.page(r(10 + 2 * i));
            p.parent(r(2)).media_box(Rect::new(0.0, 0.0, 595.0, 842.0)).contents(r(11 + 2 * i));
            p.resources().fonts().pair(Name(b"N"), r(3)).pair(Name(b"G"), r(4));
            p.finish();
            pdf.stream(r(11 + 2 * i), &c.finish());
        }
        pdf.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn texte_coupe_et_code() {
        assert_eq!(coder("Élodie 12,50\u{a0}€ œ 漢"), b"\xc9lodie 12,50\xa0\x80 \x9c ?");
        let l = couper(&"mot ".repeat(60), 10.0, 200.0);
        assert!(l.len() > 3 && l.iter().all(|x| largeur(x, 10.0) <= 200.0));
        assert!(couper(&"x".repeat(500), 10.0, 200.0).iter().all(|x| largeur(x, 10.0) <= 200.0));
    }
    #[test]
    fn plusieurs_pages() {
        let mut d = Document::default();
        d.bloc(GAUCHE, 400.0, &"Une ligne\n".repeat(120), 11.0, false);
        assert_eq!(d.pages.len(), 3);
        assert!(d.finir("Essai").starts_with(b"%PDF-"));
    }
}

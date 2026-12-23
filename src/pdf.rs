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
/// Les mêmes pour Helvetica-Bold.
const LARGEURS_GRAS: [u16; 95] = [
    278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 333, 333, 584, 584, 584, 611, 975, 722, 722, 722, 722, 667, 611, 778, 722, 278, 556, 722, 611, 833, 722, 778, 667, 778, 722,
    667, 611, 722, 667, 944, 667, 667, 611, 333, 278, 333, 584, 556, 333, 556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556, 278, 889, 611, 611, 611, 611, 389, 556, 333, 611, 556, 778, 556, 556, 500, 389, 280, 389, 584,
];
fn largeur(t: &str, corps: f32) -> f32 {
    mesurer(t, corps, false)
}
pub fn mesurer(t: &str, corps: f32, gras: bool) -> f32 {
    let l = if gras { &LARGEURS_GRAS } else { &LARGEURS };
    t.chars()
        .map(|c| match c {
            ' '..='~' => l[c as usize - 32],
            '\u{a0}' | '\u{202f}' => 278,
            '—' | '…' => 1000,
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

/// Image opaque, posée sur fond blanc.
pub struct Image {
    pub l: u32,
    pub h: u32,
    rvb: Vec<u8>,
}
impl Image {
    /// Refuse tout ce qui n'est pas un PNG de taille raisonnable, avant de le décompresser.
    pub fn lire(octets: &[u8]) -> Option<Image> {
        let mut d = png::Decoder::new(octets);
        d.set_transformations(png::Transformations::normalize_to_color8());
        let mut r = d.read_info().ok()?;
        let (l, h) = (r.info().width, r.info().height);
        if l == 0 || h == 0 || l > 1200 || h > 1200 {
            return None;
        }
        let mut t = vec![0; r.output_buffer_size()];
        let i = r.next_frame(&mut t).ok()?;
        t.truncate(i.buffer_size());
        let n = i.color_type.samples();
        let mut rvb = Vec::with_capacity((l * h * 3) as usize);
        for p in t.chunks_exact(n) {
            let (c, a) = match n {
                1 => ([p[0]; 3], 255),
                2 => ([p[0]; 3], p[1]),
                3 => ([p[0], p[1], p[2]], 255),
                _ => ([p[0], p[1], p[2]], p[3]),
            };
            rvb.extend(c.map(|c| ((c as u32 * a as u32 + 255 * (255 - a as u32)) / 255) as u8));
        }
        (rvb.len() == (l * h * 3) as usize).then_some(Image { l, h, rvb })
    }
}

pub struct Document {
    pages: Vec<Content>,
    images: Vec<Image>,
    pub y: f32,
    /// Répété en bas de chaque page. Vide : seulement le numéro, s'il y a plusieurs pages.
    pub pied: String,
}
impl Default for Document {
    fn default() -> Self {
        Document { pages: vec![Content::new()], images: vec![], y: HAUT, pied: String::new() }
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
    pub fn largeur(&self, t: &str, corps: f32) -> f32 {
        largeur(t, corps)
    }
    pub fn lignes(&self, t: &str, corps: f32, max: f32) -> Vec<String> {
        couper(t, corps, max)
    }
    /// Raccourcit avec « … » ce qui ne tient pas.
    pub fn couper_a(&self, t: &str, corps: f32, max: f32) -> String {
        if largeur(t, corps) <= max {
            return t.to_string();
        }
        let mut c: Vec<char> = t.chars().collect();
        while !c.is_empty() && largeur(&c.iter().collect::<String>(), corps) + corps > max {
            c.pop();
        }
        c.into_iter().collect::<String>() + "…"
    }
    pub fn nouvelle_page(&mut self) {
        self.pages.push(Content::new());
        self.y = HAUT;
    }
    // Dessins à une place précise, sans déplacer le curseur.
    pub fn texte(&mut self, x: f32, y: f32, t: &str, corps: f32, gras: bool, c: [f32; 3]) {
        self.page().save_state().set_fill_rgb(c[0], c[1], c[2]);
        let avant = std::mem::replace(&mut self.y, y);
        self.ecrire(x, t, corps, gras);
        self.y = avant;
        self.page().restore_state();
    }
    pub fn texte_droite(&mut self, x: f32, y: f32, t: &str, corps: f32, gras: bool, c: [f32; 3]) {
        self.texte(x - mesurer(t, corps, gras), y, t, corps, gras, c);
    }
    pub fn texte_centre(&mut self, x: f32, y: f32, t: &str, corps: f32, gras: bool, c: [f32; 3]) {
        self.texte(x - mesurer(t, corps, gras) / 2.0, y, t, corps, gras, c);
    }
    /// Texte réduit, puis coupé en dernier recours, pour tenir dans `max`.
    #[allow(clippy::too_many_arguments)]
    pub fn texte_ajuste(&mut self, x: f32, y: f32, t: &str, corps: f32, gras: bool, c: [f32; 3], max: f32, a_droite: bool) {
        let taille = (corps * max / mesurer(t, corps, gras).max(0.1)).clamp(corps * 0.6, corps);
        let mut t = t.to_string();
        while t.chars().count() > 1 && mesurer(&t, taille, gras) > max + 0.1 {
            t = t.chars().take(t.chars().count() - 2).chain(['…']).collect();
        }
        if a_droite { self.texte_droite(x, y, &t, taille, gras, c) } else { self.texte(x, y, &t, taille, gras, c) }
    }
    /// Image entière dans le cadre, collée en haut et à droite. Rend sa hauteur.
    pub fn image(&mut self, i: Image, droite: f32, haut: f32, max: (f32, f32)) -> f32 {
        let k = (max.0 / i.l as f32).min(max.1 / i.h as f32);
        let (l, h) = (i.l as f32 * k, i.h as f32 * k);
        let nom = format!("I{}", self.images.len());
        self.images.push(i);
        self.page().save_state().transform([l, 0.0, 0.0, h, droite - l, haut - h]).x_object(Name(nom.as_bytes())).restore_state();
        h
    }
    pub fn rectangle(&mut self, x: f32, y: f32, l: f32, h: f32, c: [f32; 3]) {
        self.page().save_state().set_fill_rgb(c[0], c[1], c[2]).rect(x, y, l, h).fill_nonzero().restore_state();
    }
    pub fn ligne(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, e: f32, c: [f32; 3]) {
        self.chemin(&[(x1, y1), (x2, y2)], e, c);
    }
    pub fn chemin(&mut self, p: &[(f32, f32)], e: f32, c: [f32; 3]) {
        let g = self.page();
        g.save_state().set_stroke_rgb(c[0], c[1], c[2]).set_line_width(e).set_line_join(pdf_writer::types::LineJoinStyle::RoundJoin);
        for (i, (x, y)) in p.iter().enumerate() {
            if i == 0 { g.move_to(*x, *y) } else { g.line_to(*x, *y) };
        }
        g.stroke().restore_state();
    }
    pub fn disque(&mut self, x: f32, y: f32, r: f32, c: [f32; 3]) {
        let k = r * 0.5523;
        self.page().save_state().set_fill_rgb(c[0], c[1], c[2]).move_to(x + r, y)
            .cubic_to(x + r, y + k, x + k, y + r, x, y + r).cubic_to(x - k, y + r, x - r, y + k, x - r, y)
            .cubic_to(x - r, y - k, x - k, y - r, x, y - r).cubic_to(x + k, y - r, x + r, y - k, x + r, y)
            .fill_nonzero().restore_state();
    }
    /// Tableau sur autant de pages qu'il faut. Un texte trop long est raccourci avec « … ».
    pub fn tableau(&mut self, titre: &str, titres: &[&str], lignes: &[Vec<String>]) {
        const CORPS: f32 = 8.5;
        self.bloc(GAUCHE, DROITE - GAUCHE, titre, 14.0, true);
        self.y -= 10.0;
        // Largeur utile de chaque colonne, réduite dans la même proportion si l'ensemble dépasse la page.
        let mut l: Vec<f32> = titres.iter().enumerate().map(|(i, t)| lignes.iter().map(|x| largeur(&x[i], CORPS)).fold(largeur(t, CORPS) * 1.1, f32::max).min(170.0) + 10.0).collect();
        let total: f32 = l.iter().sum();
        let dispo = DROITE - GAUCHE;
        if total > dispo {
            l.iter_mut().for_each(|x| *x *= dispo / total);
        }
        let court = |t: &str, max: f32| {
            if largeur(t, CORPS) <= max {
                return t.to_string();
            }
            let mut c: Vec<char> = t.chars().collect();
            while !c.is_empty() && largeur(&c.iter().collect::<String>(), CORPS) + CORPS > max {
                c.pop();
            }
            c.into_iter().collect::<String>() + "…"
        };
        let entete = |d: &mut Document| {
            let mut x = GAUCHE;
            for (t, w) in titres.iter().zip(&l) {
                d.ecrire(x, &court(t, w - 5.0), CORPS, true);
                x += w;
            }
            d.y -= 5.0;
            d.trait_(0.8);
            d.y -= 11.0;
        };
        entete(self);
        for ligne in lignes {
            let n = self.pages.len();
            self.place(14.0);
            if self.pages.len() > n {
                entete(self);
            }
            let mut x = GAUCHE;
            for (t, w) in ligne.iter().zip(&l) {
                self.ecrire(x, &court(t, w - 5.0), CORPS, false);
                x += w;
            }
            self.y -= 14.0;
        }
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
            if !self.pied.is_empty() {
                c.begin_text();
                c.set_font(Name(b"N"), 8.0);
                c.next_line(GAUCHE, 40.0);
                c.show(Str(&coder(&self.pied)));
                c.end_text();
            }
            if n > 1 {
                c.begin_text();
                c.set_font(Name(b"N"), 9.0);
                let page = format!("{} / {n}", i + 1);
                c.next_line(DROITE - largeur(&page, 9.0), 40.0);
                c.show(Str(page.as_bytes()));
                c.end_text();
            }
            let mut p = pdf.page(r(10 + 2 * i));
            p.parent(r(2)).media_box(Rect::new(0.0, 0.0, 595.0, 842.0)).contents(r(11 + 2 * i));
            let mut res = p.resources();
            res.fonts().pair(Name(b"N"), r(3)).pair(Name(b"G"), r(4));
            let mut x = res.x_objects();
            for j in 0..self.images.len() {
                x.pair(Name(format!("I{j}").as_bytes()), r(10 + 2 * n + j));
            }
            x.finish();
            res.finish();
            p.finish();
            pdf.stream(r(11 + 2 * i), &c.finish());
        }
        for (j, i) in self.images.iter().enumerate() {
            let t = miniz_oxide::deflate::compress_to_vec_zlib(&i.rvb, 6);
            let mut x = pdf.image_xobject(r(10 + 2 * n + j), &t);
            x.filter(pdf_writer::Filter::FlateDecode);
            x.width(i.l as i32).height(i.h as i32).bits_per_component(8);
            x.color_space().device_rgb();
        }
        pdf.finish()
    }
    pub fn nombre_de_pages(&self) -> usize {
        self.pages.len()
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

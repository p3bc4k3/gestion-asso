//! Réglages d'une association dans un seul fichier JSON : coordonnées, factures, lieux, catégories et tarifs.
use std::collections::BTreeMap;

use anyhow::Context;
use base64::Engine;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::types::Json;

use crate::journal;
use crate::pages::factures::Presentation;
use crate::pages::inscriptions::Options;
use crate::pages::reglages::creer_suivante;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Configuration {
    pub nom: String,
    adresse: String,
    identifiant: String,
    telephone: String,
    contact: String,
    #[serde(default)]
    mentions: String,
    facture: Facture,
    /// Dans l'ordre : ils renomment les lieux existants, puis complètent.
    lieux: Vec<String>,
    /// Nom, âge minimum, âge maximum : même principe.
    categories: Vec<(String, i32, i32)>,
    /// Vide : la liste existante reste.
    #[serde(default)]
    grades: Vec<String>,
    #[serde(default)]
    inscription: Option<Options>,
    /// Une ou plusieurs saisons, d'après leur première année.
    tarifs: BTreeMap<i32, Tarifs>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Facture {
    couleur_nom: String,
    couleur_titre: String,
    couleur_accent: String,
    cotisation: String,
    annee: i32,
    dernier_numero: i32,
    #[serde(default)]
    logo: String,
    #[serde(default)]
    tampon: String,
}
/// En euros.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tarifs {
    cotisation: i64,
    reduit: i64,
    fratrie: i64,
    fratrie_cumulable: bool,
    pass_sport: i64,
    minimum: i64,
    licences: BTreeMap<String, i64>,
}

pub fn lire(texte: &str) -> anyhow::Result<(Configuration, String)> {
    let c = serde_json::from_str(texte.trim_start_matches('\u{feff}')).context("fichier de configuration illisible")?;
    Ok((c, format!("{:x}", Sha256::digest(texte))))
}
async fn image(c: &mut sqlx::PgConnection, b64: &str) -> anyhow::Result<Option<i64>> {
    if b64.is_empty() {
        return Ok(None);
    }
    let o = base64::engine::general_purpose::STANDARD.decode(b64).context("image illisible")?;
    anyhow::ensure!(o.len() < 1_000_000 && crate::pdf::Image::lire(&o).is_some(), "image refusée : PNG de 1200 points de côté au plus");
    Ok(Some(sqlx::query_scalar("INSERT INTO image (png) VALUES ($1) RETURNING id").bind(o).fetch_one(c).await?))
}
/// Applique le fichier, sauf s'il l'a déjà été : les réglages changés ensuite à l'écran sont gardés.
/// Les montants des adhérents déjà inscrits ne bougent pas.
pub async fn appliquer(c: &mut sqlx::PgConnection, k: &Configuration, empreinte: &str) -> anyhow::Result<bool> {
    let deja: String = sqlx::query_scalar("SELECT configuration FROM reglages FOR UPDATE").fetch_optional(&mut *c).await?.context("l'association n'est pas encore installée")?;
    if deja == empreinte {
        return Ok(false);
    }
    let couleur = |t: &str| t.len() == 7 && t.starts_with('#') && t[1..].chars().all(|c| c.is_ascii_hexdigit());
    let f = &k.facture;
    anyhow::ensure!([&f.couleur_nom, &f.couleur_titre, &f.couleur_accent].iter().all(|t| couleur(t)), "couleur attendue sous la forme #283592");
    anyhow::ensure!(!k.nom.is_empty() && !k.adresse.is_empty() && f.dernier_numero >= 0, "nom, adresse ou numéro manquant");
    let p = Presentation { nom: f.couleur_nom.clone(), titre: f.couleur_titre.clone(), accent: f.couleur_accent.clone(), cotisation: f.cotisation.clone(), logo: image(c, &f.logo).await?, tampon: image(c, &f.tampon).await? };
    sqlx::query("UPDATE reglages SET nom=$1, adresse=$2, identifiant=$3, telephone=$4, contact=$5, mentions=$6, presentation=$7, facture_annee=$8, facture_rang=$9, configuration=$10")
        .bind(&k.nom).bind(&k.adresse).bind(&k.identifiant).bind(&k.telephone).bind(&k.contact).bind(&k.mentions).bind(Json(&p)).bind(f.annee).bind(f.dernier_numero).bind(empreinte).execute(&mut *c).await?;
    if !k.grades.is_empty() {
        sqlx::query("UPDATE reglages SET grades = $1").bind(&k.grades).execute(&mut *c).await?;
    }
    if let Some(o) = &k.inscription {
        sqlx::query("UPDATE reglages SET inscription = $1").bind(Json(o)).execute(&mut *c).await?;
    }
    let lieux: Vec<i64> = sqlx::query_scalar("SELECT id FROM lieu ORDER BY id").fetch_all(&mut *c).await?;
    for (i, nom) in k.lieux.iter().enumerate() {
        match lieux.get(i) {
            Some(id) => sqlx::query("UPDATE lieu SET nom = $1 WHERE id = $2").bind(nom).bind(id).execute(&mut *c).await?,
            None => sqlx::query("INSERT INTO lieu (nom) VALUES ($1)").bind(nom).execute(&mut *c).await?,
        };
    }
    let cats: Vec<i64> = sqlx::query_scalar("SELECT id FROM categorie ORDER BY age_min").fetch_all(&mut *c).await?;
    anyhow::ensure!(cats.len() == k.categories.len(), "{} catégories attendues", cats.len());
    for (id, (nom, min, max)) in cats.iter().zip(&k.categories) {
        sqlx::query("UPDATE categorie SET nom = $1, age_min = $2, age_max = $3 WHERE id = $4").bind(nom).bind(min).bind(max).bind(id).execute(&mut *c).await?;
    }
    let (active, annee): (i64, i32) = sqlx::query_as("SELECT s.id, s.annee FROM saison s JOIN reglages r ON r.saison_id = s.id").fetch_one(&mut *c).await?;
    for (an, t) in &k.tarifs {
        // Seules la saison en cours et la suivante se règlent : le passé ne change pas.
        let id = match an - annee {
            0 => active,
            1 => creer_suivante(c, active, *an).await?,
            _ => continue,
        };
        let prix: BTreeMap<&String, i64> = t.licences.iter().map(|(k, v)| (k, v * 100)).collect();
        sqlx::query("UPDATE saison SET base=$1, reduit=$2, fratrie=$3, cumul_fratrie=$4, pass=$5, plancher=$6, prix_licences=$7 WHERE id=$8")
            .bind(t.cotisation * 100).bind(t.reduit * 100).bind(t.fratrie * 100).bind(t.fratrie_cumulable).bind(t.pass_sport * 100).bind(t.minimum * 100).bind(Json(prix)).bind(id).execute(&mut *c).await?;
    }
    journal::ecrire(c, None, "modification", "association", None, serde_json::json!({"texte": "fichier de configuration appliqué"})).await?;
    Ok(true)
}

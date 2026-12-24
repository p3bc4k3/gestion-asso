//! Données fictives pour essayer le logiciel. Refuse de toucher à une base déjà utilisée.
use chrono::{Days, NaiveDate};
use sqlx::PgPool;

use crate::auth::hacher;
use crate::configuration::Configuration;
use crate::metier::lignes_cotisation;
use crate::pages::adherents::Contexte;
use crate::pages::saisie::poser_lignes;
use crate::pages::installation::creer_association;

pub const EMAIL: &str = "demo@exemple.fr";
pub const MOT_DE_PASSE: &str = "demonstration-locale";

pub const EMAIL_BUREAU: &str = "bureau@exemple.fr";

struct F(&'static str, [&'static str; 7], &'static [(&'static str, &'static str, &'static str, &'static str, usize, bool, bool)]);
// Famille : nom, [responsable, tél. 1, tél. 2, e-mail, adresse, code postal, ville], membres (prénom, naissance, sexe, grade, lieu, licence, document)
const FAMILLES: &[F] = &[
    F("Dupont", ["Marie Dupont", "06 39 98 10 01", "06 39 98 10 02", "dupont@exemple.fr", "12 rue des Lilas", "99100", "Villefictive"], &[("Léa", "2015-03-12", "F", "Orange", 0, true, true), ("Hugo", "2021-07-02", "M", "Blanche", 0, false, false)]),
    F("Moreau", ["Julien Moreau", "06 39 98 10 03", "", "moreau@exemple.fr", "4 place du Marché", "99200", "Bourg-Exemple"], &[("Inès", "2013-11-20", "F", "Verte", 0, true, true)]),
    F("Benali", ["", "06 39 98 10 04", "", "benali@exemple.fr", "8 avenue de la Gare", "99100", "Villefictive"], &[("Karim", "1988-05-09", "M", "Noire", 0, true, true)]),
    F("Petit", ["Sophie Petit", "06 39 98 10 05", "06 39 98 10 06", "petit@exemple.fr", "27 chemin des Vignes", "99300", "Les Essais"], &[("Chloé", "2018-01-28", "F", "Jaune", 1, false, false), ("Noé", "2016-09-15", "M", "Orange", 1, false, true)]),
    F("L'Hermitte", ["", "06 39 98 10 07", "", "lhermitte@exemple.fr", "3 rue Neuve", "99100", "Villefictive"], &[("Élodie", "1995-12-04", "F", "Marron", 0, true, true)]),
    F("Leroy", ["Marc Leroy", "06 39 98 10 08", "", "leroy@exemple.fr", "15 rue du Stade", "99200", "Bourg-Exemple"], &[("Tom", "2010-04-18", "M", "Bleue", 0, false, true)]),
    F("Roux", ["Paul Roux", "06 39 98 10 11", "", "roux@exemple.fr", "6 rue du Port", "99100", "Villefictive"], &[("Lina", "2016-08-19", "F", "Orange", 0, false, true), ("Adam", "2018-10-05", "M", "Jaune", 0, false, true)]),
    F("Faure", ["Luc Faure", "06 39 98 10 13", "", "faure@exemple.fr", "5 place de la Mairie", "99200", "Bourg-Exemple"], &[("Milo", "2017-06-22", "M", "Orange", 2, true, true), ("Anna", "2021-03-30", "F", "Blanche", 0, true, true)]),
];
const ANCIENS: &[F] = &[
    F("Fournier", ["Claire Fournier", "06 39 98 10 21", "", "fournier@exemple.fr", "9 rue des Oliviers", "99100", "Villefictive"], &[("Jade", "2014-06-11", "F", "Verte", 0, true, true)]),
    F("Rossi", ["", "06 39 98 10 23", "", "rossi@exemple.fr", "2 impasse du Moulin", "99200", "Bourg-Exemple"], &[("Nadia", "1990-10-30", "F", "Marron", 2, true, true)]),
];

/// Compte « Saisie » pour faire essayer le bureau. Seulement dans une base de démonstration.
pub async fn compte_bureau(db: &PgPool) -> anyhow::Result<()> {
    let demo: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM utilisateur WHERE email = $1)").bind(EMAIL).fetch_one(db).await?;
    anyhow::ensure!(demo, "ce compte ne se crée que dans une base de démonstration");
    let mdp = hacher(MOT_DE_PASSE.into()).await?;
    sqlx::query("INSERT INTO utilisateur (nom, email, mot_de_passe, role) VALUES ('Bureau Essai',$1,$2,'saisie') ON CONFLICT (email) DO NOTHING").bind(EMAIL_BUREAU).bind(mdp).execute(db).await?;
    Ok(())
}
pub async fn remplir(db: &PgPool) -> anyhow::Result<()> {
    remplir_avec(db, None).await
}
/// Adhérents fictifs, avec les réglages d'une vraie association si un fichier est donné.
pub async fn remplir_avec(db: &PgPool, config: Option<(Configuration, String)>) -> anyhow::Result<()> {
    let occupe: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM reglages) OR EXISTS (SELECT 1 FROM utilisateur)").fetch_one(db).await?;
    anyhow::ensure!(!occupe, "cette base est déjà utilisée : la démonstration ne s'installe que dans une base vide");
    let mdp = hacher(MOT_DE_PASSE.into()).await?;
    let mut tx = db.begin().await?;
    let lieux: Vec<String> = ["Dojo Centre", "Dojo Nord", "Dojo Sud"].map(String::from).into();
    let saison = creer_association(&mut tx, "Judo Club Exemple", true, &lieux, 21500).await?;
    sqlx::query("UPDATE saison SET reduit=-3500, fratrie=-1500, pass=-5000, prix_licences='{\"FFJDA\": 4000, \"FFCO\": 3000}' WHERE id=$1").bind(saison).execute(&mut *tx).await?;
    let passee: i64 = sqlx::query_scalar("INSERT INTO saison (libelle, annee, base) SELECT (annee-1) || '-' || annee, annee-1, base FROM saison WHERE id=$1 RETURNING id").bind(saison).fetch_one(&mut *tx).await?;
    sqlx::query("INSERT INTO utilisateur (nom, email, mot_de_passe, role, sante) VALUES ('Camille Démo',$1,$2,'admin',true)").bind(EMAIL).bind(mdp).execute(&mut *tx).await?;
    sqlx::query("UPDATE reglages SET adresse = $1, identifiant = $2, contact = $3").bind("1 rue du Dojo\n99100 Villefictive").bind("RNA W000000000 (exemple)").bind("contact@exemple.fr").execute(&mut *tx).await?;
    if let Some((k, empreinte)) = &config {
        crate::configuration::appliquer(&mut tx, k, empreinte).await?;
    }
    tx.commit().await?;

    let c = Contexte::charger(db).await?;
    let mut tx = db.begin().await?;
    for (s, l) in [(saison, FAMILLES), (passee, ANCIENS)] {
        let le = chrono::Local::now().date_naive() - Days::new(if s == saison { 60 } else { 425 });
        for F(nom, f, membres) in l {
            let fam: i64 = sqlx::query_scalar("INSERT INTO famille (responsable, tel1, tel2, email, adresse, code_postal, ville) VALUES ($1,$2,$3,$4,$5,$6,$7) RETURNING id")
                .bind(f[0]).bind(f[1]).bind(f[2]).bind(f[3]).bind(f[4]).bind(f[5]).bind(f[6]).fetch_one(&mut *tx).await?;
            for (i, (prenom, ne, sexe, grade, lieu, lic, doc)) in membres.iter().enumerate() {
                let ne: NaiveDate = ne.parse()?;
                let p: i64 = sqlx::query_scalar("INSERT INTO personne (famille_id, nom, prenom, naissance, sexe, grade) VALUES ($1,$2,$3,$4,$5,$6) RETURNING id")
                    .bind(fam).bind(nom).bind(prenom).bind(ne).bind(sexe).bind(grade).fetch_one(&mut *tx).await?;
                let a: i64 = sqlx::query_scalar("INSERT INTO adhesion (personne_id, saison_id, lieu_id, fratrie, reglement, droit_image, licence, licence_le, doc_type, doc_le, federation) VALUES ($1,$2,$3,$4,true,true,$5,$6,$7,$8,'FFJDA') RETURNING id")
                    .bind(p).bind(s).bind(c.lieux[*lieu].0).bind(i > 0)
                    .bind(lic.then_some("FFJDA")).bind(lic.then_some(le)).bind(doc.then_some("Certificat")).bind(doc.then_some(le))
                    .fetch_one(&mut *tx).await?;
                poser_lignes(&mut tx, a, "cotisation", &lignes_cotisation(&c.tarif, &c.situation(ne, grade, i > 0, false))).await?;
                poser_lignes(&mut tx, a, "licence", &c.lignes_licence(ne, "FFJDA", false)).await?;
            }
        }
    }
    sqlx::query("INSERT INTO sante (personne_id, texte) SELECT id, 'Allergie aux arachides (exemple)' FROM personne WHERE prenom = 'Chloé'").execute(&mut *tx).await?;
    for (j, d, f, k, l) in [(1, "17:30", "18:30", "Enfants", 1), (2, "18:00", "19:00", "Enfants", 0), (2, "19:00", "20:30", "Ados & Adultes", 0), (3, "14:00", "15:00", "Baby", 0), (3, "15:00", "16:00", "Enfants", 0), (4, "19:00", "20:30", "Ados & Adultes", 0), (5, "18:30", "19:30", "Enfants", 2), (6, "10:30", "11:15", "Baby", 0)] {
        sqlx::query("INSERT INTO creneau (jour, debut, fin, cours, lieu_id) VALUES ($1,$2::text::time,$3::text::time,$4,$5)").bind(j).bind(d).bind(f).bind(k).bind(c.lieux[l].0).execute(&mut *tx).await?;
    }
    // Paiements : (prénom, mode, montant, ou tout si 0, ou un tiers si -3, dépôt dans N mois)
    for (rang, (prenom, mode, m, dans)) in [("Karim", "virement", 0, 0), ("Élodie", "especes", 0, 0), ("Inès", "cheque", 0, 0), ("Tom", "cheque", -3, 0), ("Tom", "cheque", -3, 1), ("Tom", "cheque", -3, 2), ("Léa", "cheque", 10000, 1)].into_iter().enumerate() {
        let (adh, fam, du): (i64, i64, i64) = sqlx::query_as("SELECT a.id, p.famille_id, (SELECT sum(centimes)::bigint FROM adhesion_ligne WHERE adhesion_id = a.id) FROM adhesion a JOIN personne p ON p.id = a.personne_id WHERE p.prenom = $1 AND a.saison_id = $2").bind(prenom).bind(saison).fetch_one(&mut *tx).await?;
        let m = match m { 0 => du, -3 => crate::metier::partager(du, 3)[dans as usize], m => m };
        let cheque = mode == "cheque";
        let r: i64 = sqlx::query_scalar("INSERT INTO reglement (famille_id, saison_id, mode, centimes, le, numero, mois, etat, auteur_id, envoi, rang) VALUES ($1,$2,$3,$4, current_date - (15 + 13 * $9), $5, CASE WHEN $6 THEN (date_trunc('month', current_date) + make_interval(months => $7))::date END, $8, (SELECT min(id) FROM utilisateur), 'demo', $9) RETURNING id")
            .bind(fam).bind(saison).bind(mode).bind(m).bind(if cheque { format!("00012{rang:02}") } else { String::new() }).bind(cheque).bind(dans).bind(if cheque { "recu" } else { "valide" }).bind(rang as i32).fetch_one(&mut *tx).await?;
        sqlx::query("INSERT INTO affectation (reglement_id, adhesion_id, centimes) VALUES ($1,$2,$3)").bind(r).bind(adh).bind(m).execute(&mut *tx).await?;
    }
    for (i, (prenom, m, dans)) in [("Tom", 5000, None), ("Inès", 5000, Some(1))].into_iter().enumerate() {
        sqlx::query("INSERT INTO caution (adhesion_id, mode, centimes, le, mois, auteur_id, envoi) SELECT a.id, 'cheque', $1, current_date - 30, (date_trunc('month', current_date) + make_interval(months => $2))::date, (SELECT min(id) FROM utilisateur), $3 FROM adhesion a JOIN personne p ON p.id = a.personne_id WHERE p.prenom = $4 AND a.saison_id = $5")
            .bind(m).bind(dans).bind(format!("demo-{i}")).bind(prenom).bind(saison).execute(&mut *tx).await?;
    }
    // Six semaines d'appels, avec une assiduité différente d'une personne à l'autre.
    sqlx::query("INSERT INTO seance (creneau_id, le) SELECT k.id, d::date FROM creneau k, generate_series(current_date - 42, current_date - 1, interval '1 day') d WHERE extract(isodow FROM d) = k.jour").execute(&mut *tx).await?;
    sqlx::query("INSERT INTO presence (seance_id, personne_id, auteur_id) SELECT s.id, p.id, (SELECT min(id) FROM utilisateur) FROM seance s JOIN creneau k ON k.id = s.creneau_id JOIN saison an ON an.id = $1
        JOIN adhesion a ON a.saison_id = an.id JOIN personne p ON p.id = a.personne_id JOIN categorie c ON an.annee - extract(year FROM p.naissance) BETWEEN c.age_min AND c.age_max
        WHERE c.cours = k.cours AND (a.lieu_id = k.lieu_id OR p.id % 3 = 0) AND (s.id * 7 + p.id * 5) % 10 < 7 AND p.prenom <> 'Milo'").bind(saison).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

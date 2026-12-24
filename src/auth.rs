//! Mots de passe, sessions et garde placée devant toutes les routes.
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString, rand_core::OsRng};
use argon2::Argon2;
use axum::extract::{MatchedPath, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Redirect, Response};
use rand::RngCore;
use sha2::{Digest, Sha256};
use sqlx::PgPool;

use crate::droits::{Action, Utilisateur, action_requise};
use crate::erreurs::{Erreur, Resultat};
use crate::Etat;

pub const LONGUEUR_MIN: usize = 12;
const ESSAIS_MAX: i64 = 8;

#[derive(Clone)]
pub struct Session(pub String);

pub fn jeton() -> String {
    let mut o = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut o);
    hexa(&o)
}
fn hexa(o: &[u8]) -> String {
    o.iter().map(|b| format!("{b:02x}")).collect()
}
/// Seule l'empreinte est gardée en base : une fuite de la base ne donne aucun jeton utilisable.
pub fn empreinte(j: &str) -> String {
    hexa(&Sha256::digest(j.as_bytes()))
}

pub async fn hacher(mdp: String) -> anyhow::Result<String> {
    tokio::task::spawn_blocking(move || {
        Argon2::default()
            .hash_password(mdp.as_bytes(), &SaltString::generate(&mut OsRng))
            .map(|h| h.to_string())
            .map_err(|e| anyhow::anyhow!("argon2 : {e}"))
    })
    .await?
}
async fn verifier(mdp: String, hache: Option<String>) -> anyhow::Result<bool> {
    // Compte inconnu : même travail, pour ne pas révéler par la durée quels comptes existent.
    static LEURRE: tokio::sync::OnceCell<String> = tokio::sync::OnceCell::const_new();
    let connu = hache.is_some();
    let h = match hache {
        Some(h) => h,
        None => LEURRE.get_or_try_init(|| hacher(jeton())).await?.clone(),
    };
    tokio::task::spawn_blocking(move || {
        let h = PasswordHash::new(&h).map_err(|e| anyhow::anyhow!("argon2 : {e}"))?;
        Ok(Argon2::default().verify_password(mdp.as_bytes(), &h).is_ok() && connu)
    })
    .await?
}
pub fn mot_de_passe_valable(a: &str, b: &str) -> Result<(), String> {
    if a.chars().count() < LONGUEUR_MIN {
        return Err(format!("Choisissez un mot de passe d'au moins {LONGUEUR_MIN} caractères."));
    }
    if a.len() > 1000 {
        return Err("Ce mot de passe est trop long.".into());
    }
    if a != b {
        return Err("Les deux mots de passe sont différents.".into());
    }
    Ok(())
}

pub enum Connexion {
    Ouverte(String),
    Refusee,
    TropDEssais,
}
/// Compte et note un essai d'un seul geste, même si plusieurs arrivent ensemble. Faux : trop d'essais en 15 minutes.
pub async fn noter_essai(db: &PgPool, quoi: &str, max: i64) -> sqlx::Result<bool> {
    let cle = empreinte(quoi);
    let mut tx = db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1))").bind(&cle).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM tentative WHERE le < now() - interval '15 minutes'").execute(&mut *tx).await?;
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM tentative WHERE cle = $1").bind(&cle).fetch_one(&mut *tx).await?;
    if n < max {
        sqlx::query("INSERT INTO tentative (cle) VALUES ($1)").bind(&cle).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(n < max)
}
pub async fn connecter(db: &PgPool, email: &str, mdp: String) -> anyhow::Result<Connexion> {
    let email = email.trim().to_lowercase();
    if !noter_essai(db, &email, ESSAIS_MAX).await? {
        return Ok(Connexion::TropDEssais);
    }

    let u: Option<(i64, String)> =
        sqlx::query_as("SELECT id, mot_de_passe FROM utilisateur WHERE email = $1 AND actif AND mot_de_passe IS NOT NULL")
            .bind(&email)
            .fetch_optional(db)
            .await?;
    let id = u.as_ref().map(|u| u.0);
    if !verifier(mdp, u.map(|u| u.1)).await? {
        return Ok(Connexion::Refusee);
    }
    let id = id.expect("compte vérifié");
    sqlx::query("DELETE FROM tentative WHERE cle = $1").bind(empreinte(&email)).execute(db).await?;
    Ok(Connexion::Ouverte(ouvrir(db, id).await?))
}
pub async fn ouvrir(db: &PgPool, id: i64) -> anyhow::Result<String> {
    let j = jeton();
    let mut tx = db.begin().await?;
    sqlx::query("DELETE FROM session WHERE vue_le < now() - interval '12 hours' OR creee_le < now() - interval '30 days'").execute(&mut *tx).await?;
    // Avec la double authentification, la session n'ouvre rien tant que le code n'est pas donné.
    let validee: bool = sqlx::query_scalar("INSERT INTO session (empreinte, utilisateur_id, validee) SELECT $1, id, totp IS NULL FROM utilisateur WHERE id = $2 RETURNING validee").bind(empreinte(&j)).bind(id).fetch_one(&mut *tx).await?;
    if validee {
        crate::journal::ecrire(&mut tx, Some(id), "connexion", "utilisateur", Some(id), serde_json::json!({})).await?;
    }
    tx.commit().await?;
    Ok(j)
}

fn nom_cookie(sur: bool) -> &'static str {
    if sur { "__Host-session" } else { "session" }
}
pub fn poser_cookie(st: &Etat, jeton: Option<&str>) -> HeaderValue {
    let s = if st.cookie_sur { "; Secure" } else { "" };
    let (v, age) = jeton.map_or(("", 0), |j| (j, 30 * 86400));
    HeaderValue::from_str(&format!("{}={v}; Path=/; HttpOnly; SameSite=Lax; Max-Age={age}{s}", nom_cookie(st.cookie_sur))).expect("cookie")
}
fn lire_cookie(h: &HeaderMap, sur: bool) -> Option<String> {
    let nom = nom_cookie(sur);
    h.get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|p| p.trim().split_once('=').filter(|(n, _)| *n == nom).map(|(_, v)| v.to_string()))
}

/// Un formulaire n'est accepté que s'il vient de notre propre site.
fn meme_origine(h: &HeaderMap) -> bool {
    let t = |n: &str| h.get(n).and_then(|v| v.to_str().ok());
    if let Some(s) = t("sec-fetch-site") {
        return s == "same-origin";
    }
    match (t("origin").and_then(|o| o.split_once("://")), t("host")) {
        (Some((_, o)), Some(hote)) => o.eq_ignore_ascii_case(hote),
        _ => false,
    }
}

pub async fn garde(State(st): State<Etat>, mut req: Request, suite: Next) -> Resultat {
    let methode = req.method().clone();
    let chemin = req.extensions().get::<MatchedPath>().map(|m| m.as_str().to_string()).ok_or(Erreur::Introuvable)?;
    let action = action_requise(methode.as_str(), &chemin).ok_or(Erreur::Interdit)?;
    if methode != Method::GET && methode != Method::HEAD && !meme_origine(req.headers()) {
        return Err(Erreur::Interdit);
    }
    if action != Action::Public {
        let session = match lire_cookie(req.headers(), st.cookie_sur) {
            Some(j) => {
                let e = empreinte(&j);
                #[derive(sqlx::FromRow)]
                struct Rangee {
                    #[sqlx(flatten)]
                    u: Utilisateur,
                    validee: bool,
                    double: bool,
                }
                let u: Option<Rangee> = sqlx::query_as(
                    "SELECT u.id, u.nom, u.email, u.role, u.sante, s.validee, u.totp IS NOT NULL AS double FROM session s JOIN utilisateur u ON u.id = s.utilisateur_id
                     WHERE s.empreinte = $1 AND u.actif AND s.vue_le > now() - interval '12 hours' AND s.creee_le > now() - interval '30 days'",
                )
                .bind(&e)
                .fetch_optional(&st.db)
                .await?;
                u.map(|u| (e, u))
            }
            None => None,
        };
        let htmx = req.headers().contains_key("hx-request");
        // htmx remplacerait un morceau de page : lui demander de changer de page.
        let envoyer = |vers: &str| if htmx { ([("hx-redirect", vers)], "").into_response() } else { Redirect::to(vers).into_response() };
        let Some((e, r)) = session else {
            let pret: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM reglages)").fetch_one(&st.db).await?;
            let vers = if pret { "/connexion" } else { "/installation" };
            return Ok(envoyer(vers));
        };
        sqlx::query("UPDATE session SET vue_le = now() WHERE empreinte = $1 AND vue_le < now() - interval '5 minutes'").bind(&e).execute(&st.db).await?;
        let u = r.u;
        if chemin != "/deconnexion" {
            if !r.validee && chemin != "/connexion/code" {
                return Ok(envoyer("/connexion/code"));
            }
            if r.validee && !r.double && !chemin.starts_with("/securite") && crate::pages::securite::obligatoire(&st, u.role) {
                return Ok(envoyer("/securite"));
            }
        }
        if !u.peut(action) {
            return Err(Erreur::Interdit);
        }
        req.extensions_mut().insert(Session(e));
        req.extensions_mut().insert(u);
    }
    Ok(suite.run(req).await)
}

const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; manifest-src 'self'; form-action 'self'; base-uri 'none'";
/// Pages que le site de l'association peut montrer dans un cadre. Aucune ne se sert d'une session.
const INTEGRABLES: [&str; 3] = ["/inscription", "/inscription/quitter", "/certificat"];
/// « https://club.fr/inscription » : l'origine, avec et sans www. Rien si l'adresse contient autre chose qu'un nom de site.
pub fn origines(site: &str) -> Option<String> {
    let hote = site.strip_prefix("https://")?.split(['/', '?', '#']).next()?.to_ascii_lowercase();
    if hote.is_empty() || !hote.chars().all(|c| c.is_ascii_alphanumeric() || ".-:".contains(c)) {
        return None;
    }
    let nu = hote.strip_prefix("www.").unwrap_or(&hote);
    Some(format!("https://{nu} https://www.{nu}"))
}
pub async fn entetes(State(st): State<Etat>, req: Request, suite: Next) -> Response {
    let statique = req.uri().path().starts_with("/static/");
    let cadre = if INTEGRABLES.contains(&req.uri().path()) { crate::pages::inscriptions::options(&st).await.ok().and_then(|o| origines(&o.site)) } else { None };
    let mut r = suite.run(req).await;
    let h = r.headers_mut();
    h.insert("content-security-policy", HeaderValue::from_str(&format!("{CSP}; frame-ancestors {}", cadre.as_deref().unwrap_or("'none'"))).unwrap_or(HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'")));
    let mut pose = |n: &'static str, v: &'static str| {
        h.insert(n, HeaderValue::from_static(v));
    };
    pose("x-content-type-options", "nosniff");
    pose("referrer-policy", "same-origin");
    pose("cache-control", if statique { "public, max-age=3600" } else { "no-store" });
    r
}

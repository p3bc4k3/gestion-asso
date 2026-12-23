//! Double authentification : activation, code à la connexion, codes de secours.
use axum::Form;
use axum::extract::{Extension, State};
use axum::response::{IntoResponse, Redirect};
use maud::{Markup, PreEscaped, html};
use serde::Deserialize;
use serde_json::json;

use crate::auth::{Session, empreinte, noter_essai};
use crate::double;
use crate::droits::{Role, Utilisateur};
use crate::erreurs::{Erreur, Resultat};
use crate::vues::{a_corriger, page_simple};
use crate::{Etat, journal};

const CODES: usize = 8;
/// Rôles qui manipulent l'argent ou les comptes.
pub fn obligatoire(st: &Etat, r: Role) -> bool {
    st.double_auth && matches!(r, Role::Admin | Role::Tresorier)
}
#[derive(Deserialize)]
pub struct Code {
    #[serde(default)]
    code: String,
}
fn champ_code(libelle: &str) -> Markup {
    html! { div.g { label.f { span { (libelle) } input id="c-code" name="code" required autocomplete="one-time-code" autocapitalize="none" maxlength="20" autofocus; } } }
}
fn sortir() -> Markup {
    html! { form.esp method="post" action="/deconnexion" { button.t { "Se déconnecter" } } }
}

fn vue_code(e: Option<&str>) -> Markup {
    page_simple("Vérification", html! {
        p.sub { "Saisissez le code à 6 chiffres affiché par votre application d'authentification." }
        @if let Some(e) = e { p.msg.ko role="alert" { (e) } }
        form method="post" action="/connexion/code" { (champ_code("Code")) button.p.esp { "Continuer" } }
        p.foot { "Téléphone perdu ? Saisissez un de vos codes de secours. S'il n'en reste plus, un autre administrateur peut réinitialiser votre double authentification." }
        (sortir())
    })
}
pub async fn demander() -> Markup {
    vue_code(None)
}
/// Vrai si le code est bon. Un code déjà utilisé est refusé, même s'il est encore affiché.
async fn consommer(c: &mut sqlx::PgConnection, id: i64, saisi: &str, secours: bool) -> sqlx::Result<bool> {
    let cle: Option<String> = sqlx::query_scalar("SELECT totp FROM utilisateur WHERE id = $1 FOR UPDATE").bind(id).fetch_one(&mut *c).await?;
    let Some(cle) = cle else { return Ok(false) };
    if let Some(p) = double::verifier(&cle, saisi) {
        return Ok(sqlx::query("UPDATE utilisateur SET totp_pas = $1 WHERE id = $2 AND totp_pas < $1").bind(p).bind(id).execute(c).await?.rows_affected() == 1);
    }
    if !secours {
        return Ok(false);
    }
    Ok(sqlx::query("DELETE FROM code_secours WHERE utilisateur_id = $1 AND empreinte = $2").bind(id).bind(empreinte_secours(id, saisi)).execute(c).await?.rows_affected() == 1)
}
fn empreinte_secours(id: i64, c: &str) -> String {
    let c: String = c.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    empreinte(&format!("secours:{id}:{c}"))
}
pub async fn verifier(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Extension(s): Extension<Session>, Form(f): Form<Code>) -> Resultat {
    let cle = format!("code:{}", u.id);
    if !noter_essai(&st.db, &cle, 6).await? {
        return Ok(a_corriger(vue_code(Some("Trop d'essais. Réessayez dans 15 minutes."))));
    }
    let mut tx = st.db.begin().await?;
    if !consommer(&mut tx, u.id, &f.code, true).await? {
        return Ok(a_corriger(vue_code(Some("Ce code n'est pas valable. Attendez le suivant et réessayez."))));
    }
    sqlx::query("UPDATE session SET validee = true WHERE empreinte = $1").bind(&s.0).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM tentative WHERE cle = $1").bind(empreinte(&cle)).execute(&mut *tx).await?;
    journal::ecrire(&mut tx, Some(u.id), "connexion", "utilisateur", Some(u.id), json!({})).await?;
    tx.commit().await?;
    Ok(Redirect::to("/").into_response())
}

async fn page(st: &Etat, u: &Utilisateur, e: Option<&str>) -> Resultat<Markup> {
    let (active, essai): (bool, Option<String>) = sqlx::query_as("SELECT totp IS NOT NULL, totp_essai FROM utilisateur WHERE id = $1").bind(u.id).fetch_one(&st.db).await?;
    let force = obligatoire(st, u.role);
    let erreur = html! { @if let Some(e) = e { p.msg.ko role="alert" { (e) } } };
    if active {
        let n: i64 = sqlx::query_scalar("SELECT count(*) FROM code_secours WHERE utilisateur_id = $1").bind(u.id).fetch_one(&st.db).await?;
        return Ok(page_simple("Sécurité", html! {
            p.ok { "La double authentification est activée." }
            p.sub { (n) " code" @if n != 1 { "s" } " de secours disponible" @if n != 1 { "s" } "." }
            (erreur)
            h2 { "Modifier" }
            form method="post" {
                (champ_code("Code actuel"))
                button.p.esp formaction="/securite/codes" { "Créer de nouveaux codes de secours" }
                @if !force { button.t.ko.esp formaction="/securite/desactiver" { "Désactiver la double authentification" } }
            }
            a.t.esp href="/" { "Retour à l'accueil" }
        }));
    }
    let cle = match essai {
        Some(c) => c,
        None => {
            // Deux onglets ouverts ensemble montrent la même clé.
            sqlx::query_scalar("UPDATE utilisateur SET totp_essai = coalesce(totp_essai, $1) WHERE id = $2 RETURNING totp_essai").bind(double::nouvelle_cle()).bind(u.id).fetch_one(&st.db).await?
        }
    };
    let association: String = sqlx::query_scalar("SELECT nom FROM reglages").fetch_one(&st.db).await?;
    let qr = qrcode::QrCode::new(double::adresse(&cle, &association, &u.email)).map_err(|e| anyhow::anyhow!("QR code : {e}"))?;
    let svg = qr.render::<qrcode::render::svg::Color>().min_dimensions(220, 220).build();
    let svg = svg.split_once("?>").map_or(svg.as_str(), |x| x.1).to_string();
    let groupes = cle.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c)).collect::<Vec<_>>().join(" ");
    Ok(page_simple("Double authentification", html! {
        @if force { p.sub { "Votre rôle donne accès aux paiements ou aux comptes : une deuxième vérification est obligatoire." } }
        @else { p.sub { "En plus du mot de passe, un code affiché sur votre téléphone sera demandé à chaque connexion." } }
        ol.etapes {
            li { "Installez une application d'authentification : Bitwarden, Google Authenticator, Aegis…" }
            li { "Scannez ce code." }
            li { "Saisissez les 6 chiffres affichés." }
        }
        div.qr role="img" aria-label="Code à scanner" { (PreEscaped(svg)) }
        details { summary { "Impossible de scanner ?" } p.foot { "Saisissez cette clé dans l'application :" } p.cle { (groupes) } }
        (erreur)
        form method="post" action="/securite" { (champ_code("Code")) button.p.esp { "Activer" } }
        @if force { (sortir()) } @else { a.t.esp href="/" { "Plus tard" } }
    }))
}
pub async fn voir(State(st): State<Etat>, Extension(u): Extension<Utilisateur>) -> Resultat {
    Ok(page(&st, &u, None).await?.into_response())
}
/// Remplace les codes de secours et les rend, pour les afficher une seule fois.
async fn refaire_codes(c: &mut sqlx::PgConnection, id: i64) -> sqlx::Result<Vec<String>> {
    sqlx::query("DELETE FROM code_secours WHERE utilisateur_id = $1").bind(id).execute(&mut *c).await?;
    let l: Vec<String> = (0..CODES).map(|_| double::code_secours()).collect();
    for x in &l {
        sqlx::query("INSERT INTO code_secours (utilisateur_id, empreinte) VALUES ($1,$2)").bind(id).bind(empreinte_secours(id, x)).execute(&mut *c).await?;
    }
    Ok(l)
}
fn vue_codes(l: &[String]) -> Markup {
    page_simple("Codes de secours", html! {
        p.sub { "Gardez ces codes dans votre gestionnaire de mots de passe ou sur papier. Chacun remplace une fois votre téléphone. " b { "Ils ne seront plus affichés." } }
        div.g.esp { ul.codes { @for c in l { li { (c) } } } }
        a.p.bt.esp href="/" { "C'est noté" }
    })
}
pub async fn activer(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Extension(s): Extension<Session>, Form(f): Form<Code>) -> Resultat {
    if !noter_essai(&st.db, &format!("code:{}", u.id), 6).await? {
        return Ok(a_corriger(page(&st, &u, Some("Trop d'essais. Réessayez dans 15 minutes.")).await?));
    }
    let mut tx = st.db.begin().await?;
    let cle: Option<String> = sqlx::query_scalar("SELECT totp_essai FROM utilisateur WHERE id = $1 AND totp IS NULL FOR UPDATE").bind(u.id).fetch_optional(&mut *tx).await?.flatten();
    let Some(pas) = cle.as_deref().and_then(|c| double::verifier(c, &f.code)) else {
        drop(tx);
        return Ok(a_corriger(page(&st, &u, Some("Ce code n'est pas valable. Vérifiez l'heure de votre téléphone, puis réessayez.")).await?));
    };
    sqlx::query("UPDATE utilisateur SET totp = totp_essai, totp_essai = NULL, totp_pas = $1 WHERE id = $2").bind(pas).bind(u.id).execute(&mut *tx).await?;
    let l = refaire_codes(&mut tx, u.id).await?;
    // Les connexions faites avec le seul mot de passe sont fermées.
    sqlx::query("DELETE FROM session WHERE utilisateur_id = $1 AND empreinte <> $2").bind(u.id).bind(&s.0).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM tentative WHERE cle = $1").bind(empreinte(&format!("code:{}", u.id))).execute(&mut *tx).await?;
    journal::ecrire(&mut tx, Some(u.id), "double_activee", "utilisateur", Some(u.id), json!({})).await?;
    tx.commit().await?;
    Ok(vue_codes(&l).into_response())
}
/// Le code actuel est redemandé : une session laissée ouverte ne suffit pas pour toucher à la sécurité.
async fn avec_code(st: &Etat, u: &Utilisateur, f: &Code, tx: &mut sqlx::PgConnection) -> Resultat<Option<&'static str>> {
    if !noter_essai(&st.db, &format!("code:{}", u.id), 6).await? {
        return Ok(Some("Trop d'essais. Réessayez dans 15 minutes."));
    }
    Ok((!consommer(tx, u.id, &f.code, false).await?).then_some("Ce code n'est pas valable, ou vient de servir. Attendez le suivant."))
}
pub async fn nouveaux_codes(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Form(f): Form<Code>) -> Resultat {
    let mut tx = st.db.begin().await?;
    if let Some(e) = avec_code(&st, &u, &f, &mut tx).await? {
        drop(tx);
        return Ok(a_corriger(page(&st, &u, Some(e)).await?));
    }
    let l = refaire_codes(&mut tx, u.id).await?;
    journal::ecrire(&mut tx, Some(u.id), "double_codes", "utilisateur", Some(u.id), json!({})).await?;
    tx.commit().await?;
    Ok(vue_codes(&l).into_response())
}
pub async fn retirer(c: &mut sqlx::PgConnection, auteur: Option<i64>, id: i64) -> sqlx::Result<()> {
    sqlx::query("UPDATE utilisateur SET totp = NULL, totp_essai = NULL, totp_pas = 0 WHERE id = $1").bind(id).execute(&mut *c).await?;
    sqlx::query("DELETE FROM code_secours WHERE utilisateur_id = $1").bind(id).execute(&mut *c).await?;
    journal::ecrire(c, auteur, "double_retiree", "utilisateur", Some(id), json!({})).await
}
pub async fn desactiver(State(st): State<Etat>, Extension(u): Extension<Utilisateur>, Form(f): Form<Code>) -> Resultat {
    if obligatoire(&st, u.role) {
        return Err(Erreur::Interdit);
    }
    let mut tx = st.db.begin().await?;
    if let Some(e) = avec_code(&st, &u, &f, &mut tx).await? {
        drop(tx);
        return Ok(a_corriger(page(&st, &u, Some(e)).await?));
    }
    retirer(&mut tx, Some(u.id), u.id).await?;
    tx.commit().await?;
    Ok(Redirect::to("/").into_response())
}

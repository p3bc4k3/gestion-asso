//! Envoi des e-mails préparés dans la table `courriel`.
use std::time::Duration;

use anyhow::Context;
use lettre::message::header::ContentType;
use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{Address, AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};

use crate::Etat;

#[derive(Default)]
#[allow(clippy::large_enum_variant)]
pub enum Courrier {
    /// Essai local : rien ne part jamais, même si un serveur est configuré.
    #[default]
    Essai,
    Absent,
    Smtp { transport: AsyncSmtpTransport<Tokio1Executor>, adresse: Address },
}
impl Courrier {
    pub fn depuis_env(essai: bool) -> anyhow::Result<Courrier> {
        if essai {
            return Ok(Courrier::Essai);
        }
        let v = |n: &str| std::env::var(n).unwrap_or_default().trim().to_string();
        let serveur = v("SMTP_SERVEUR");
        if serveur.is_empty() {
            return Ok(Courrier::Absent);
        }
        let port: u16 = match v("SMTP_PORT").as_str() {
            "" => 587,
            p => p.parse().context("SMTP_PORT n'est pas un nombre")?,
        };
        let (utilisateur, mdp) = (v("SMTP_UTILISATEUR"), v("SMTP_MOT_DE_PASSE"));
        let expediteur = Some(v("SMTP_EXPEDITEUR")).filter(|e| !e.is_empty()).unwrap_or(utilisateur.clone());
        let adresse = expediteur.parse().context("SMTP_EXPEDITEUR n'est pas une adresse e-mail")?;
        let b = if v("SMTP_CHIFFREMENT") == "aucun" {
            // Pour un relais sur la même machine. Jamais de mot de passe en clair sur le réseau.
            anyhow::ensure!(utilisateur.is_empty() && mdp.is_empty(), "SMTP_CHIFFREMENT=aucun est réservé à un relais sans mot de passe");
            AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&serveur)
        } else if port == 465 {
            AsyncSmtpTransport::<Tokio1Executor>::relay(&serveur)?
        } else {
            AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&serveur)?
        };
        let b = b.port(port).timeout(Some(Duration::from_secs(30)));
        let b = if utilisateur.is_empty() { b } else { b.credentials(Credentials::new(utilisateur, mdp)) };
        Ok(Courrier::Smtp { transport: b.build(), adresse })
    }
    pub fn pret(&self) -> bool {
        !matches!(self, Courrier::Absent)
    }
}

pub struct Piece {
    pub nom: String,
    pub pdf: Vec<u8>,
}
/// Rend `false` si l'envoi est seulement simulé.
pub async fn envoyer(st: &Etat, a: &str, objet: &str, corps: &str, piece: Option<Piece>) -> anyhow::Result<bool> {
    let (transport, adresse) = match &*st.courrier {
        Courrier::Essai => return Ok(false),
        Courrier::Absent => anyhow::bail!("L'envoi d'e-mails n'est pas configuré."),
        Courrier::Smtp { transport, adresse } => (transport, adresse),
    };
    let (nom, contact): (String, String) = sqlx::query_as("SELECT nom, contact FROM reglages").fetch_one(&st.db).await?;
    let mut m = Message::builder().from(Mailbox::new(Some(nom), adresse.clone())).to(a.parse().context("adresse e-mail non valable")?).subject(objet).message_id(None);
    if let Ok(c) = contact.parse::<Address>() {
        m = m.reply_to(Mailbox::new(None, c));
    }
    let m = match piece {
        None => m.singlepart(SinglePart::plain(corps.to_string())),
        Some(p) => m.multipart(MultiPart::mixed().singlepart(SinglePart::plain(corps.to_string())).singlepart(Attachment::new(p.nom).body(p.pdf, ContentType::parse("application/pdf")?))),
    }?;
    transport.send(m).await?;
    Ok(true)
}

/// Envoie tout ce qui attend, un e-mail à la fois. Deux appels en parallèle ne prennent jamais le même.
#[allow(clippy::type_complexity)]
pub async fn vider(st: Etat) {
    loop {
        let l: Result<Option<(i64, String, String, String, Option<i64>)>, _> = sqlx::query_as(
            "UPDATE courriel SET etat = 'en_cours' WHERE id = (SELECT id FROM courriel WHERE etat = 'a_envoyer' ORDER BY id LIMIT 1 FOR UPDATE SKIP LOCKED) RETURNING id, destinataire, objet, corps, facture_id",
        )
        .fetch_optional(&st.db)
        .await;
        let (id, a, objet, corps, facture) = match l {
            Ok(Some(x)) => x,
            Ok(None) => return,
            Err(e) => return tracing::error!("lecture des e-mails à envoyer : {e:#}"),
        };
        let r = async {
            let piece = match facture {
                Some(f) => Some(crate::pages::factures::piece(&st, f).await?),
                None => None,
            };
            envoyer(&st, &a, &objet, &corps, piece).await
        }
        .await;
        let (etat, erreur) = match &r {
            Ok(true) => ("envoye", String::new()),
            Ok(false) => ("essai", String::new()),
            Err(e) => {
                tracing::warn!("e-mail {id} non envoyé : {e:#}");
                ("echec", format!("{e:#}").chars().take(500).collect())
            }
        };
        if let Err(e) = sqlx::query("UPDATE courriel SET etat = $1, erreur = $2, envoye_le = now() WHERE id = $3").bind(etat).bind(erreur).bind(id).execute(&st.db).await {
            return tracing::error!("e-mail {id} : résultat non enregistré : {e:#}");
        }
        if matches!(r, Ok(true)) {
            // Les messageries limitent le rythme d'envoi.
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }
}
/// Au démarrage : reprend ce qui attendait. Un envoi coupé en route n'est pas refait tout seul, il est peut-être parti.
pub async fn reprendre(st: &Etat) -> sqlx::Result<()> {
    sqlx::query("UPDATE courriel SET etat = 'echec', erreur = 'Le logiciel s''est arrêté pendant l''envoi. L''e-mail est peut-être parti : vérifiez avant de le renvoyer.' WHERE etat = 'en_cours'").execute(&st.db).await?;
    tokio::spawn(vider(st.clone()));
    Ok(())
}

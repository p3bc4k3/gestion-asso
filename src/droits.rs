//! Qui peut faire quoi. Une route absente de `ROUTES` est refusée.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Professeur,
    Lecture,
    Saisie,
    Tresorier,
    Admin,
}

impl Role {
    pub const TOUS: [Role; 5] = [Role::Professeur, Role::Lecture, Role::Saisie, Role::Tresorier, Role::Admin];
    pub fn code(self) -> &'static str {
        match self {
            Role::Professeur => "professeur",
            Role::Lecture => "lecture",
            Role::Saisie => "saisie",
            Role::Tresorier => "tresorier",
            Role::Admin => "admin",
        }
    }
    pub fn libelle(self) -> &'static str {
        match self {
            Role::Professeur => "Professeur",
            Role::Lecture => "Lecture seule",
            Role::Saisie => "Saisie",
            Role::Tresorier => "Trésorier",
            Role::Admin => "Administrateur",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Accessible sans compte.
    Public,
    /// Toute personne connectée.
    Compte,
    VoirAdherents,
    ModifierAdherents,
    VoirSante,
    /// Dépôt en banque, encaissement, rejet.
    Banque,
    /// Faire l'appel, voir le contact et la santé des participants.
    Presences,
    Administrer,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct Utilisateur {
    pub id: i64,
    pub nom: String,
    pub email: String,
    pub role: Role,
    pub sante: bool,
}

impl Utilisateur {
    pub fn peut(&self, a: Action) -> bool {
        use Role::*;
        match a {
            Action::Public | Action::Compte => true,
            Action::VoirAdherents => self.role != Professeur,
            Action::ModifierAdherents => matches!(self.role, Saisie | Tresorier | Admin),
            Action::VoirSante => self.role == Admin || (self.role == Saisie && self.sante),
            Action::Banque => matches!(self.role, Tresorier | Admin),
            Action::Presences => matches!(self.role, Professeur | Saisie | Admin),
            Action::Administrer => self.role == Admin,
        }
    }
}

pub const ROUTES: &[(&str, &str, Action)] = &[
    ("GET", "/sante-service", Action::Public),
    ("GET", "/static/{fichier}", Action::Public),
    ("GET", "/installation", Action::Public),
    ("POST", "/installation", Action::Public),
    ("GET", "/connexion", Action::Public),
    ("POST", "/connexion", Action::Public),
    ("GET", "/invitation/{jeton}", Action::Public),
    ("POST", "/invitation/{jeton}", Action::Public),
    ("POST", "/deconnexion", Action::Compte),
    ("GET", "/connexion/code", Action::Compte),
    ("POST", "/connexion/code", Action::Compte),
    ("GET", "/securite", Action::Compte),
    ("POST", "/securite", Action::Compte),
    ("POST", "/securite/codes", Action::Compte),
    ("POST", "/securite/desactiver", Action::Compte),
    ("POST", "/utilisateurs/{id}/double", Action::Administrer),
    ("GET", "/", Action::Compte),
    ("GET", "/plus", Action::Compte),
    ("GET", "/adherents", Action::VoirAdherents),
    ("GET", "/adherents/{id}", Action::VoirAdherents),
    ("GET", "/adherents/filtres", Action::VoirAdherents),
    ("GET", "/adherents/nouveau", Action::ModifierAdherents),
    ("POST", "/adherents/nouveau", Action::ModifierAdherents),
    ("GET", "/adherents/{id}/modifier", Action::ModifierAdherents),
    ("POST", "/adherents/{id}/modifier", Action::ModifierAdherents),
    ("GET", "/adherents/{id}/sante", Action::VoirSante),
    ("POST", "/adherents/{id}/sante", Action::VoirSante),
    ("GET", "/adherents/{id}/validation/{genre}", Action::ModifierAdherents),
    ("GET", "/adherents/{id}/reinscrire", Action::ModifierAdherents),
    ("POST", "/adherents/{id}/reinscrire", Action::ModifierAdherents),
    ("GET", "/inscription", Action::Public),
    ("POST", "/inscription", Action::Public),
    ("GET", "/inscription/membre", Action::Public),
    ("POST", "/inscription/tarif", Action::Public),
    ("GET", "/demandes", Action::ModifierAdherents),
    ("GET", "/demandes/{id}", Action::ModifierAdherents),
    ("POST", "/demandes/{id}/accepter", Action::ModifierAdherents),
    ("POST", "/demandes/{id}/refuser", Action::ModifierAdherents),
    ("GET", "/reglages/inscription", Action::Administrer),
    ("POST", "/reglages/inscription", Action::Administrer),
    ("GET", "/depot/{jeton}", Action::Public),
    ("POST", "/depot/{jeton}", Action::Public),
    ("GET", "/certificat", Action::Public),
    ("POST", "/certificat", Action::Public),
    ("GET", "/inscription/quitter", Action::Public),
    ("GET", "/documents/{id}/rattacher", Action::VoirSante),
    ("POST", "/documents/{id}/rattacher", Action::VoirSante),
    ("GET", "/documents/{id}", Action::VoirSante),
    ("GET", "/documents/{id}/voir", Action::VoirSante),
    ("POST", "/documents/{id}/supprimer", Action::VoirSante),
    ("GET", "/adherents/{id}/documents", Action::VoirSante),
    ("POST", "/adherents/{id}/documents", Action::VoirSante),
    ("POST", "/adherents/{id}/documents/refuser", Action::VoirSante),
    ("GET", "/adherents/{id}/document", Action::ModifierAdherents),
    ("POST", "/adherents/{id}/document", Action::ModifierAdherents),
    ("POST", "/adherents/{id}/lien", Action::ModifierAdherents),
    ("GET", "/reinscriptions", Action::ModifierAdherents),
    ("GET", "/validations/{genre}", Action::ModifierAdherents),
    ("GET", "/validations/{genre}/confirmer", Action::ModifierAdherents),
    ("POST", "/validations/{genre}", Action::ModifierAdherents),
    ("POST", "/validations/{genre}/retirer", Action::ModifierAdherents),
    ("POST", "/adherents/calcul", Action::ModifierAdherents),
    ("POST", "/adherents/{id}/recalculer", Action::ModifierAdherents),
    ("GET", "/adherents/{id}/montant", Action::ModifierAdherents),
    ("POST", "/adherents/{id}/montant", Action::ModifierAdherents),
    ("GET", "/adherents/{id}/paiement", Action::ModifierAdherents),
    ("POST", "/adherents/{id}/paiement", Action::ModifierAdherents),
    ("POST", "/adherents/{id}/paiement/apercu", Action::ModifierAdherents),
    ("GET", "/paiements", Action::VoirAdherents),
    ("GET", "/paiements/{id}", Action::VoirAdherents),
    ("POST", "/paiements/{id}/annuler", Action::ModifierAdherents),
    ("POST", "/paiements/{id}/mois", Action::ModifierAdherents),
    ("POST", "/paiements/{id}/rejeter", Action::Banque),
    ("GET", "/cheques", Action::ModifierAdherents),
    ("GET", "/cheques/deposer", Action::Banque),
    ("POST", "/cheques/deposer", Action::Banque),
    ("POST", "/cheques/encaisser/{id}", Action::Banque),
    ("GET", "/factures", Action::ModifierAdherents),
    ("POST", "/factures", Action::ModifierAdherents),
    ("GET", "/factures/nouvelle", Action::ModifierAdherents),
    ("GET", "/factures/{id}", Action::ModifierAdherents),
    ("GET", "/factures/{id}/pdf", Action::ModifierAdherents),
    ("GET", "/factures/{id}/avoir", Action::ModifierAdherents),
    ("POST", "/factures/{id}/avoir", Action::ModifierAdherents),
    ("GET", "/image/{id}", Action::ModifierAdherents),
    ("GET", "/reglages/facture", Action::Administrer),
    ("POST", "/reglages/facture", Action::Administrer),
    ("GET", "/reglages/association", Action::Administrer),
    ("POST", "/reglages/association", Action::Administrer),
    ("GET", "/rappels", Action::ModifierAdherents),
    ("POST", "/rappels", Action::ModifierAdherents),
    ("GET", "/rappels/message", Action::ModifierAdherents),
    ("POST", "/rappels/apercu", Action::ModifierAdherents),
    ("GET", "/courriels", Action::ModifierAdherents),
    ("GET", "/courriels/{id}", Action::ModifierAdherents),
    ("POST", "/courriels/{id}/renvoyer", Action::ModifierAdherents),
    ("GET", "/factures/{id}/courriel", Action::ModifierAdherents),
    ("POST", "/factures/{id}/courriel", Action::ModifierAdherents),
    ("POST", "/reglages/courriel", Action::Administrer),
    ("GET", "/reglages/courriel", Action::Administrer),
    ("GET", "/adherents/{id}/caution", Action::ModifierAdherents),
    ("POST", "/adherents/{id}/caution", Action::ModifierAdherents),
    ("GET", "/cautions/{id}", Action::VoirAdherents),
    ("POST", "/cautions/{id}/rendre", Action::ModifierAdherents),
    ("POST", "/cautions/{id}/mois", Action::ModifierAdherents),
    ("POST", "/cautions/{id}/annuler", Action::ModifierAdherents),
    ("POST", "/cautions/{id}/encaisser", Action::Banque),
    ("POST", "/cautions/{id}/rembourser", Action::Banque),
    ("GET", "/statistiques", Action::VoirAdherents),
    ("GET", "/exports", Action::ModifierAdherents),
    ("POST", "/exports", Action::ModifierAdherents),
    ("GET", "/statistiques/graphique", Action::VoirAdherents),
    ("POST", "/statistiques/graphique", Action::VoirAdherents),
    ("POST", "/statistiques/ordre", Action::VoirAdherents),
    ("GET", "/statistiques/pdf", Action::VoirAdherents),
    ("GET", "/presences", Action::Presences),
    ("POST", "/presences", Action::Presences),
    ("GET", "/presences/chercher", Action::Presences),
    ("POST", "/presences/invite", Action::Presences),
    ("GET", "/presences/contact/{id}", Action::Presences),
    ("GET", "/reglages/creneau", Action::Administrer),
    ("POST", "/reglages/creneau", Action::Administrer),
    ("GET", "/utilisateurs", Action::Administrer),
    ("GET", "/utilisateurs/nouveau", Action::Administrer),
    ("POST", "/utilisateurs/nouveau", Action::Administrer),
    ("GET", "/utilisateurs/{id}", Action::Administrer),
    ("POST", "/utilisateurs/{id}", Action::Administrer),
    ("POST", "/utilisateurs/{id}/invitation", Action::Administrer),
    ("GET", "/journal", Action::Administrer),
    ("GET", "/reglages", Action::Administrer),
    ("GET", "/reglages/tarifs", Action::Administrer),
    ("POST", "/reglages/tarifs", Action::Administrer),
    ("GET", "/reglages/lieu", Action::Administrer),
    ("POST", "/reglages/lieu", Action::Administrer),
    ("GET", "/reglages/saison", Action::Administrer),
    ("POST", "/reglages/saison", Action::Administrer),
];

pub fn action_requise(methode: &str, chemin: &str) -> Option<Action> {
    let m = if methode == "HEAD" { "GET" } else { methode };
    ROUTES.iter().find(|r| r.0 == m && r.1 == chemin).map(|r| r.2)
}

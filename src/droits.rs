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
    ("GET", "/reinscriptions", Action::ModifierAdherents),
    ("GET", "/validations/{genre}", Action::ModifierAdherents),
    ("GET", "/validations/{genre}/confirmer", Action::ModifierAdherents),
    ("POST", "/validations/{genre}", Action::ModifierAdherents),
    ("POST", "/validations/{genre}/retirer", Action::ModifierAdherents),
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

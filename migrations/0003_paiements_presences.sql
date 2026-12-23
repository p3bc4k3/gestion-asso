-- Licences dans le montant dû
ALTER TABLE saison ADD COLUMN prix_licences jsonb NOT NULL DEFAULT '{}';
ALTER TABLE categorie ADD COLUMN licence_offerte boolean NOT NULL DEFAULT false;
ALTER TABLE adhesion ADD COLUMN federation text NOT NULL DEFAULT '', ADD COLUMN licence_offerte boolean NOT NULL DEFAULT false;
UPDATE adhesion SET federation = coalesce(licence, (SELECT federations[1] FROM reglages), '');
ALTER TABLE adhesion_ligne ADD COLUMN genre text NOT NULL DEFAULT 'cotisation' CHECK (genre IN ('cotisation','licence'));

-- Paiements : montant, mode et date ne changent jamais. On annule puis on ressaisit.
CREATE TABLE remise (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  le date NOT NULL,
  auteur_id bigint NOT NULL REFERENCES utilisateur(id),
  cree_le timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE reglement (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  famille_id bigint NOT NULL REFERENCES famille(id),
  saison_id bigint NOT NULL REFERENCES saison(id),
  mode text NOT NULL CHECK (mode IN ('cheque','especes','virement','autre')),
  centimes bigint NOT NULL CHECK (centimes > 0),
  le date NOT NULL,
  numero text NOT NULL DEFAULT '',
  banque text NOT NULL DEFAULT '',
  mois date,
  etat text NOT NULL CHECK (etat IN ('valide','recu','remis','encaisse','annule','rejete')),
  remise_id bigint REFERENCES remise(id),
  motif text NOT NULL DEFAULT '',
  clos_le timestamptz,
  clos_par bigint REFERENCES utilisateur(id),
  auteur_id bigint NOT NULL REFERENCES utilisateur(id),
  cree_le timestamptz NOT NULL DEFAULT now(),
  -- Un même envoi répété (double clic, réseau) ne crée rien de plus.
  envoi text NOT NULL,
  rang int NOT NULL,
  UNIQUE (envoi, rang),
  CHECK ((mode = 'cheque') = (mois IS NOT NULL)),
  CHECK (mode = 'cheque' OR etat IN ('valide','annule')),
  CHECK (mode <> 'cheque' OR etat <> 'valide'),
  CHECK (etat NOT IN ('annule','rejete') OR (motif <> '' AND clos_le IS NOT NULL AND clos_par IS NOT NULL)),
  CHECK (etat NOT IN ('remis','encaisse','rejete') OR remise_id IS NOT NULL)
);
CREATE INDEX ON reglement (famille_id, saison_id);
CREATE INDEX ON reglement (etat) WHERE mode = 'cheque';
CREATE TABLE affectation (
  reglement_id bigint NOT NULL REFERENCES reglement(id),
  adhesion_id bigint NOT NULL REFERENCES adhesion(id),
  centimes bigint NOT NULL CHECK (centimes > 0),
  PRIMARY KEY (reglement_id, adhesion_id)
);
CREATE INDEX ON affectation (adhesion_id);

-- Planning et présences
CREATE TABLE creneau (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  jour int NOT NULL CHECK (jour BETWEEN 1 AND 7),
  debut time NOT NULL,
  fin time NOT NULL,
  cours text NOT NULL DEFAULT '',
  lieu_id bigint NOT NULL REFERENCES lieu(id),
  actif boolean NOT NULL DEFAULT true,
  CHECK (debut < fin)
);
CREATE TABLE seance (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  creneau_id bigint NOT NULL REFERENCES creneau(id),
  le date NOT NULL,
  UNIQUE (creneau_id, le)
);
CREATE TABLE presence (
  seance_id bigint NOT NULL REFERENCES seance(id),
  personne_id bigint NOT NULL REFERENCES personne(id),
  auteur_id bigint NOT NULL REFERENCES utilisateur(id),
  PRIMARY KEY (seance_id, personne_id)
);
CREATE INDEX ON presence (personne_id);
CREATE TABLE invite (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  seance_id bigint NOT NULL REFERENCES seance(id),
  nom text NOT NULL CHECK (nom <> ''),
  UNIQUE (seance_id, nom)
);

GRANT SELECT, INSERT ON remise, reglement, affectation, seance TO gestion_asso_app;
GRANT UPDATE (etat, mois, remise_id, motif, clos_le, clos_par) ON reglement TO gestion_asso_app;
GRANT SELECT, INSERT, UPDATE ON creneau TO gestion_asso_app;
GRANT SELECT, INSERT, DELETE ON presence, invite TO gestion_asso_app;

CREATE TABLE saison (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  libelle text NOT NULL UNIQUE,
  annee int NOT NULL UNIQUE,
  base bigint NOT NULL CHECK (base >= 0),
  reduit bigint NOT NULL DEFAULT 0 CHECK (reduit <= 0),
  fratrie bigint NOT NULL DEFAULT 0 CHECK (fratrie <= 0),
  pass bigint NOT NULL DEFAULT 0 CHECK (pass <= 0),
  plancher bigint NOT NULL DEFAULT 0 CHECK (plancher >= 0),
  cumul_fratrie boolean NOT NULL DEFAULT true
);
CREATE TABLE reglages (
  id int PRIMARY KEY CHECK (id = 1),
  nom text NOT NULL CHECK (nom <> ''),
  saison_id bigint NOT NULL REFERENCES saison(id),
  grades text[] NOT NULL DEFAULT '{}',
  grades_reduits text[] NOT NULL DEFAULT '{}',
  federations text[] NOT NULL DEFAULT '{}'
);
CREATE TABLE lieu (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  nom text NOT NULL UNIQUE CHECK (nom <> '')
);
CREATE TABLE categorie (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  nom text NOT NULL UNIQUE,
  age_min int NOT NULL,
  age_max int NOT NULL,
  cours text NOT NULL,
  tarif_reduit boolean NOT NULL DEFAULT false,
  CHECK (age_min <= age_max)
);
CREATE TABLE famille (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  responsable text NOT NULL DEFAULT '',
  tel1 text NOT NULL DEFAULT '',
  tel2 text NOT NULL DEFAULT '',
  email text NOT NULL UNIQUE CHECK (email = lower(email)),
  adresse text NOT NULL DEFAULT '',
  code_postal text NOT NULL DEFAULT '',
  ville text NOT NULL DEFAULT ''
);
CREATE TABLE personne (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  famille_id bigint NOT NULL REFERENCES famille(id),
  nom text NOT NULL CHECK (nom <> ''),
  prenom text NOT NULL CHECK (prenom <> ''),
  naissance date NOT NULL,
  sexe text NOT NULL DEFAULT '' CHECK (sexe IN ('','F','M')),
  grade text NOT NULL DEFAULT '',
  tel text NOT NULL DEFAULT '',
  version int NOT NULL DEFAULT 1,
  UNIQUE (famille_id, nom, prenom, naissance)
);
-- À part : lue seulement par les personnes autorisées.
CREATE TABLE sante (
  personne_id bigint PRIMARY KEY REFERENCES personne(id),
  texte text NOT NULL
);
CREATE TABLE adhesion (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  personne_id bigint NOT NULL REFERENCES personne(id),
  saison_id bigint NOT NULL REFERENCES saison(id),
  lieu_id bigint NOT NULL REFERENCES lieu(id),
  fratrie boolean NOT NULL DEFAULT false,
  reglement boolean NOT NULL DEFAULT false,
  droit_image boolean NOT NULL DEFAULT false,
  pass_code text NOT NULL DEFAULT '',
  doc_type text CHECK (doc_type IN ('Certificat','Attestation')),
  doc_le date,
  licence text,
  licence_numero text NOT NULL DEFAULT '',
  licence_le date,
  cree_le timestamptz NOT NULL DEFAULT now(),
  UNIQUE (personne_id, saison_id),
  CHECK ((doc_type IS NULL) = (doc_le IS NULL)),
  CHECK ((licence IS NULL) = (licence_le IS NULL))
);
CREATE INDEX ON adhesion (saison_id);
CREATE TABLE adhesion_ligne (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  adhesion_id bigint NOT NULL REFERENCES adhesion(id),
  libelle text NOT NULL,
  centimes bigint NOT NULL
);
CREATE INDEX ON adhesion_ligne (adhesion_id);

GRANT USAGE ON SCHEMA public TO gestion_asso_app;
GRANT SELECT, INSERT, UPDATE ON utilisateur, reglages, saison, lieu, categorie, famille, personne, sante, adhesion TO gestion_asso_app;
GRANT SELECT, INSERT, UPDATE, DELETE ON invitation, session, tentative, installation, adhesion_ligne TO gestion_asso_app;
GRANT DELETE ON sante TO gestion_asso_app;
GRANT SELECT, INSERT ON journal TO gestion_asso_app;

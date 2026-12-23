-- Les réductions deviennent propres à chaque saison : la suivante se prépare sans toucher à celle en cours.
ALTER TABLE saison ADD COLUMN cat_reduites bigint[] NOT NULL DEFAULT '{}', ADD COLUMN cat_offertes bigint[] NOT NULL DEFAULT '{}', ADD COLUMN grades_reduits text[] NOT NULL DEFAULT '{}';
UPDATE saison SET
  cat_reduites = coalesce((SELECT array_agg(id ORDER BY id) FROM categorie WHERE tarif_reduit), '{}'),
  cat_offertes = coalesce((SELECT array_agg(id ORDER BY id) FROM categorie WHERE licence_offerte), '{}'),
  grades_reduits = coalesce((SELECT grades_reduits FROM reglages), '{}');
ALTER TABLE categorie DROP COLUMN tarif_reduit, DROP COLUMN licence_offerte;
ALTER TABLE reglages DROP COLUMN grades_reduits;

-- Coordonnées imprimées sur les factures
ALTER TABLE reglages ADD COLUMN adresse text NOT NULL DEFAULT '', ADD COLUMN identifiant text NOT NULL DEFAULT '', ADD COLUMN contact text NOT NULL DEFAULT '', ADD COLUMN mentions text NOT NULL DEFAULT '';

-- Une facture ne change jamais : un avoir l'annule.
CREATE TABLE facture (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  annee int NOT NULL,
  rang int NOT NULL CHECK (rang > 0),
  le date NOT NULL,
  saison_id bigint NOT NULL REFERENCES saison(id),
  famille_id bigint NOT NULL REFERENCES famille(id),
  total bigint NOT NULL,
  contenu jsonb NOT NULL,
  avoir_de bigint UNIQUE REFERENCES facture(id),
  auteur_id bigint NOT NULL REFERENCES utilisateur(id),
  cree_le timestamptz NOT NULL DEFAULT now(),
  UNIQUE (annee, rang),
  CHECK ((avoir_de IS NULL AND total >= 0) OR (avoir_de IS NOT NULL AND total <= 0))
);
CREATE TABLE facture_adhesion (
  facture_id bigint NOT NULL REFERENCES facture(id),
  adhesion_id bigint NOT NULL REFERENCES adhesion(id),
  PRIMARY KEY (facture_id, adhesion_id)
);
CREATE INDEX ON facture_adhesion (adhesion_id);
GRANT SELECT, INSERT ON facture, facture_adhesion TO gestion_asso_app;

-- Certificats et attestations : déposés par la famille avec un lien personnel, ou ajoutés par le bureau.
CREATE TABLE document (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  saison_id bigint NOT NULL REFERENCES saison(id),
  personne_id bigint REFERENCES personne(id),
  -- Tant que la demande d'inscription n'est pas acceptée : la demande, et la place de la personne dedans.
  demande_id bigint REFERENCES demande(id),
  rang int,
  nature text NOT NULL CHECK (nature IN ('Certificat', 'Attestation')),
  etat text NOT NULL DEFAULT 'attente' CHECK (etat IN ('attente', 'accepte')),
  mime text NOT NULL CHECK (mime IN ('application/pdf', 'image/jpeg', 'image/png')),
  contenu bytea NOT NULL,
  depose_le timestamptz NOT NULL DEFAULT now(),
  -- Vide : déposé par la famille.
  depose_par bigint REFERENCES utilisateur(id),
  CHECK ((personne_id IS NULL) = (demande_id IS NOT NULL)),
  CHECK ((demande_id IS NULL) = (rang IS NULL))
);
-- Photos et PDF sont déjà compressés.
ALTER TABLE document ALTER COLUMN contenu SET STORAGE EXTERNAL;
CREATE INDEX ON document (personne_id);
CREATE INDEX ON document (demande_id);
CREATE TABLE lien_depot (
  empreinte text PRIMARY KEY,
  famille_id bigint REFERENCES famille(id),
  demande_id bigint REFERENCES demande(id),
  expire_le timestamptz NOT NULL DEFAULT now() + interval '60 days',
  CHECK ((famille_id IS NULL) <> (demande_id IS NULL))
);
GRANT SELECT, INSERT, DELETE, UPDATE (personne_id, demande_id, rang, nature, etat) ON document TO gestion_asso_app;
GRANT SELECT, INSERT, DELETE, UPDATE (famille_id, demande_id) ON lien_depot TO gestion_asso_app;

-- Demandes envoyées par les familles. Rien n'entre dans les adhérents sans validation du bureau.
ALTER TABLE reglages ADD COLUMN inscription jsonb NOT NULL DEFAULT '{}';
ALTER TABLE famille ADD COLUMN email2 text NOT NULL DEFAULT '';
CREATE TABLE demande (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  saison_id bigint NOT NULL REFERENCES saison(id),
  cree_le timestamptz NOT NULL DEFAULT now(),
  envoi text NOT NULL UNIQUE,
  resume text NOT NULL,
  -- Vidé dès que la demande est traitée : les informations sont alors dans la fiche, ou refusées.
  contenu jsonb NOT NULL,
  etat text NOT NULL DEFAULT 'attente' CHECK (etat IN ('attente', 'acceptee', 'refusee')),
  traite_par bigint REFERENCES utilisateur(id),
  traite_le timestamptz
);
CREATE INDEX ON demande (etat, id);
GRANT SELECT, INSERT, UPDATE (etat, traite_par, traite_le, contenu) ON demande TO gestion_asso_app;

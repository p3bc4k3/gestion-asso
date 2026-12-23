-- Présentation des factures, propre à chaque association.
ALTER TABLE reglages ADD COLUMN telephone text NOT NULL DEFAULT '',
  ADD COLUMN presentation jsonb NOT NULL DEFAULT '{}',
  -- Dernier numéro utilisé dans l'ancien outil, pour continuer la suite de cette année-là.
  ADD COLUMN facture_annee int NOT NULL DEFAULT 0,
  ADD COLUMN facture_rang int NOT NULL DEFAULT 0 CHECK (facture_rang >= 0);
-- Logo et tampon. Jamais modifiés : une facture garde ceux du jour de sa création.
CREATE TABLE image (
  id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  png bytea NOT NULL CHECK (octet_length(png) < 1000000)
);
GRANT SELECT, INSERT ON image TO gestion_asso_app;

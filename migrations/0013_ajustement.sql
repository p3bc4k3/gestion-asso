-- Montant dû décidé au cas par cas : une ligne d'ajustement, avec son motif. Le motif ne va jamais sur la facture.
ALTER TABLE adhesion_ligne DROP CONSTRAINT adhesion_ligne_genre_check;
ALTER TABLE adhesion_ligne ADD CONSTRAINT adhesion_ligne_genre_check CHECK (genre IN ('cotisation','licence','ajustement'));
ALTER TABLE adhesion_ligne ADD COLUMN motif text NOT NULL DEFAULT '';
CREATE UNIQUE INDEX un_ajustement ON adhesion_ligne (adhesion_id) WHERE genre = 'ajustement';

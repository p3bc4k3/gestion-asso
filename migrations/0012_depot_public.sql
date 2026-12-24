-- Droit à l'image : l'accord pour les réseaux sociaux est demandé à part. Sans réponse, il n'est pas donné.
ALTER TABLE adhesion ADD COLUMN image_reseaux boolean NOT NULL DEFAULT false;
-- Dépôt par la page publique : ce que la famille a déclaré, quand la personne n'est pas retrouvée toute seule.
ALTER TABLE document ADD COLUMN declare jsonb;
ALTER TABLE document DROP CONSTRAINT document_check;
ALTER TABLE document ADD CONSTRAINT document_a_qui CHECK (num_nonnulls(personne_id, demande_id, declare) = 1);
GRANT UPDATE (declare) ON document TO gestion_asso_app;

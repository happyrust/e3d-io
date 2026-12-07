-- ref16-set: storage type 16 (implicit ISPE) on the setup's empty ZONE, null -> the insulation spec
-- 13245/918008 that BRAN 24384/26229 of the same file references: one ISPE table entry is added.
-- The ZONE is new and empty, so only the ZONE itself changes; ispe-populated-zone is the same on a
-- ZONE with descendants, whose SPAMAP ISPE recomputes (DCHC).
={{SETUP0}}
ISPE =13245/918008

-- ref16-set: storage type 16 (implicit ISPE) on the setup's empty ZONE, null -> the insulation spec
-- 13245/918008 that BRAN 24384/26229 of the same file references: one ISPE table entry is added.
-- The ZONE is new and empty because ISPE recomputes the SPAMAP of every descendant (DCHC), and
-- e3d-io refuses a recompute it cannot carry out (ZONE 24384/47 holds nouns without a built-in box).
={{SETUP0}}
ISPE =13245/918008

-- A7: what E3D gives a smooth BEND whose catalogue component (/A150/00BZ0000:100, SPRE 13245/634173) has no GMRE, inserted after m2 of the 4-member probe BRAN.
-- setup: tools/e3d/spamap_probes/setup/branch_tree.json
-- setup-catalogues: ams000\ams5052_0001
-- branch-mode
-- watch: {{SETUP1}} {{SETUP2}} {{SETUP3}} {{SETUP4}} {{SETUP5}}
-- comment: A7 probe - GMRE-less BEND
={{SETUP3}}
NEW BEND
POS E 52500 N 50000 U 50000
SPRE =13245/634173
LSTU =13244/108774
ARRI 1
LEAV 2
Q ANGL
Q RADI

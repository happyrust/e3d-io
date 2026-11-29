-- Task 2.13(a): modify middle member m3 (SETUP4) POS on a 4-member BRAN written by USER e3dio.
-- setup: tools/e3d/spamap_probes/setup/branch_tree.json
-- setup-catalogues: ams000\ams5052_0001
-- branch-mode
-- watch: {{SETUP1}} {{SETUP2}} {{SETUP3}} {{SETUP4}} {{SETUP5}}
-- expect-k: {{SETUP3}}:1=rewritten {{SETUP4}}:0=rewritten {{SETUP4}}:1=rewritten
-- comment: e3d-io branch probe 2.13a - middle member POS
={{SETUP4}}
Q REF
Q POS
POS E 53150 N 50000 U 50000
handle any
  $P PROBE-SET-ERROR $!!error.text
endhandle
Q POS

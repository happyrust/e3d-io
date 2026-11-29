-- Task 2.13(b): delete middle member m3 (SETUP4) on a 4-member BRAN written by USER e3dio.
-- setup: tools/e3d/spamap_probes/setup/branch_tree.json
-- setup-catalogues: ams000\ams5052_0001
-- branch-mode
-- watch: {{SETUP1}} {{SETUP2}} {{SETUP3}} {{SETUP4}} {{SETUP5}}
-- expect-k: {{SETUP3}}:1=rewritten {{SETUP4}}:0=vanished {{SETUP4}}:1=vanished
-- comment: e3d-io branch probe 2.13b - delete middle member
={{SETUP4}}
Q REF
DELETE FTUB
handle any
  $P PROBE-DELETE-ERROR $!!error.text
endhandle

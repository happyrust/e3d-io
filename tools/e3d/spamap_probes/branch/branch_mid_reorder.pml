-- Task 2.13(e): reorder m3 (SETUP4) before m2 (SETUP3) on a 4-member BRAN in E3D.
-- setup: tools/e3d/spamap_probes/setup/branch_tree.json
-- setup-catalogues: ams000\ams5052_0001
-- branch-mode
-- watch: {{SETUP1}} {{SETUP2}} {{SETUP3}} {{SETUP4}} {{SETUP5}}
-- expect-k: {{SETUP1}}:1=same {{SETUP2}}:0=rewritten {{SETUP2}}:1=rewritten {{SETUP3}}:0=rewritten {{SETUP3}}:1=rewritten {{SETUP4}}:0=rewritten {{SETUP4}}:1=vanished {{SETUP5}}:0=rewritten {{SETUP5}}:1=same
-- comment: e3d-io branch probe 2.13e - reorder middle member
={{SETUP1}}
REORDER ={{SETUP4}} BEFORE ={{SETUP3}}
handle any
  $P PROBE-REORDER-ERROR $!!error.text
endhandle
Q MEM

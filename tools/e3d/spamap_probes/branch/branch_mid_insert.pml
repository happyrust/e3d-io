-- Task 2.13(c): insert a new middle member between m2 (SETUP3) and m3 (SETUP4) in E3D.
-- setup: tools/e3d/spamap_probes/setup/branch_tree.json
-- setup-catalogues: ams000\ams5052_0001
-- branch-mode
-- watch: {{SETUP1}} {{SETUP2}} {{SETUP3}} {{SETUP4}} {{SETUP5}}
-- expect-k: {{SETUP1}}:1=same {{SETUP2}}:0=same {{SETUP2}}:1=same {{SETUP3}}:0=same {{SETUP3}}:1=rewritten {{SETUP4}}:0=same {{SETUP4}}:1=same {{SETUP5}}:0=same {{SETUP5}}:1=same
-- comment: e3d-io branch probe 2.13c - insert middle member
={{SETUP3}}
NEW FTUB
COPY ={{SETUP3}}
POS E 52500 N 50000 U 50000
handle any
  $P PROBE-INSERT-ERROR $!!error.text
endhandle
Q REF
Q POS

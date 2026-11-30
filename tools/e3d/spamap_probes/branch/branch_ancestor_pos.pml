-- Task 2.13(d): modify ancestor ZONE (SETUP0) POS over PIPE -> BRAN (SETUP2) -> m1..m3 (SETUP3..5).
-- setup: tools/e3d/spamap_probes/setup/branch_under_zone.json
-- setup-catalogues: ams000\ams5052_0001
-- branch-mode
-- watch: {{SETUP2}} {{SETUP3}} {{SETUP4}} {{SETUP5}}
-- expect-k: {{SETUP2}}:1=rewritten {{SETUP3}}:0=rewritten {{SETUP3}}:1=rewritten {{SETUP4}}:0=rewritten {{SETUP4}}:1=rewritten {{SETUP5}}:0=rewritten {{SETUP5}}:1=rewritten
-- comment: e3d-io branch probe 2.13d - ancestor ZONE POS
={{SETUP0}}
Q REF
POS E 250 N 0 U 0
handle any
  $P PROBE-ANCESTOR-ERROR $!!error.text
endhandle
Q POS

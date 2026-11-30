-- Task 2.13(f): INCLUDE a2 (SETUP3) from branA (SETUP1) into branB (SETUP5) after b2 (SETUP7).
-- Old tree branA: MovedOut -> WholeTree (a1 SETUP2 k=0,1 and a3 SETUP4 k=0 rewritten).
-- New tree branB: MovedIn -> local queue (b1 SETUP6 k=0,1 same; b2 SETUP7 k=0 same, k=1 rewritten; a2 SETUP3 k=0,1 rewritten; b3 SETUP8 k=0,1 same).
-- setup: tools/e3d/spamap_probes/setup/two_branches.json
-- setup-catalogues: ams000\ams5052_0001
-- branch-mode
-- watch: {{SETUP1}} {{SETUP2}} {{SETUP3}} {{SETUP4}} {{SETUP5}} {{SETUP6}} {{SETUP7}} {{SETUP8}}
-- expect-k: {{SETUP2}}:0=rewritten {{SETUP2}}:1=rewritten {{SETUP4}}:0=rewritten {{SETUP3}}:0=rewritten {{SETUP3}}:1=rewritten {{SETUP6}}:0=same {{SETUP6}}:1=same {{SETUP7}}:0=same {{SETUP7}}:1=rewritten {{SETUP8}}:0=same {{SETUP8}}:1=same
-- comment: e3d-io branch probe 2.13f - INCLUDE member between two BRANs
={{SETUP5}}
INCLUDE ={{SETUP3}} AFTER ={{SETUP7}}
handle any
  $P PROBE-INCLUDE-ERROR $!!error.text
endhandle
Q MEM

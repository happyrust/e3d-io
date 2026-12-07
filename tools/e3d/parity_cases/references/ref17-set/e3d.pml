-- ref17-set: storage type 17 (explicit reference array MDSYSF) on EQUI 24384/24776, empty -> the
-- setup's system group SYS1. The corpus's MDSYSF targets live in ams251046, which this MDB does not
-- hold (E3D: "Undefined reference"), and E3D refuses a target that is not a system group ("Trying to
-- put a reference of illegal type"), so the setup files SYGPWL > SYGPAR > SYSGRP x2 in this database.
=24384/24776
MDSYSF ={{SETUP2}}

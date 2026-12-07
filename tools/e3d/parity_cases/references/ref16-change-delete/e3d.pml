-- ref16-change-delete: the plan's case. GPITEM GPREF from BOX 24384/24777 to EQUI 24384/24776, then
-- DELETE the BOX it referenced before, in one session.
={{SETUP2}}
GPREF =24384/24776
=24384/24777
DELETE BOX

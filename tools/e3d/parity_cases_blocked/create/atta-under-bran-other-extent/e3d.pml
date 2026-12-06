-- create (AF-61): NEW ATTA under BRAN 32576/2, which sits in extent 32576 (bucket 3).
-- E3D numbers it in the bucket the session claims, page 1's first unclaimed entry 24384,
-- not in its owner's extent (docs/evidence/2026-12-07-b3-new-extent.md, V3: 24384/26731).
-- Blocked (AF-66, docs/evidence/2026-12-07-b4-af61-live.md): the refno and the records agree,
-- but E3D leaves the BRAN's CLAIM session as it was while e3d-io moves it to the new session.
=32576/2
NEW ATTA

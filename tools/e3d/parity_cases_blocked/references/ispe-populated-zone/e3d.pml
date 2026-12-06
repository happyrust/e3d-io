-- blocked: ISPE on ZONE 24384/47, which holds STRU, SCTN, PANE and other nouns below it.
-- ISPE recomputes the SPAMAP of every descendant (DCHC); e3d-io has no built-in box for most of
-- them and refuses the write under SpatialPolicy::Require (MissingAabb NoValue). Runs once the
-- boxes of the nouns below this ZONE are implemented.
=24384/47
ISPE =13245/918008

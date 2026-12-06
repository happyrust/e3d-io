//! The direction specifications catalogue point geometry stores for
//! `PTCA.Ptcdirection`.
//!
//! E3D prints these as `Z`, as `X ( 45 ) Z`, or as a whole chain of turns:
//! `AXIS -Y ( 45 ) -X ( 45 ) Z`. The record holds a length, a two word header,
//! an opcode, and then the directions with an expression between each pair:
//!
//! ```text
//! 16 5 2 22 | 11 | 9 1 101 6 23040 0 6 0 6 | 15 | 61
//!              X       ( 45 )                 Z
//! ```
//!
//! The expression is an ordinary [`crate::record::catalogue_pml`] program,
//! count word and all — the same one that renders `( 0.5 * ATTRIB PARA[20 ] )`
//! elsewhere in the catalogue. Only the frame around it is new here.
//!
//! Codes 11 to 16 are `X -X Y -Y Z -Z`. The 2026-08-27 capture read back all
//! six, in both the leading position and the trailing one, and no other code
//! appears in any of the 43 stored values `ams7000_0001` holds. The opcode
//! counts the directions, so `21` is a bare axis and `23` is two turns.
//!
//! `AXIS` prefixes the first direction only when it points down an axis
//! backwards: E3D writes `AXIS -X ( 45 ) Y` but plain `X ( 45 ) Y`, and a
//! negative direction later in the chain stays bare.
//!
//! An expression this cannot read makes the whole specification `None`. Half a
//! chain of turns would be a different direction, not a partial one.
//!
//! # The component form
//!
//! PDMS also writes a direction as a plain vector — `X 1260 Y 0 Z 0` — and that
//! is stored under a different opcode, wrapped in its own header and trailer:
//!
//! ```text
//! 49 5 2 52 | 1 33 | 11 | <18 word program> | 13 | <10> | 15 | <10> | 61 71
//!                     X    0.7 * RPRO LENG    Y   OFFY    Z   OFFZ
//! ```
//!
//! Each named axis is **scaled** by the expression that follows it and the three
//! are summed, where the turn form rotates one axis toward the next. Both end at
//! `61`; the component form adds `71` behind it.
//!
//! Evidence (`examples/ptcd_census` over SLYK `acw5001` + `acw0212`, 890 PTCA):
//! 767 use the turn form (610 bare axis, 77 one turn, 80 two turns) and **6 use
//! this one**, all six on `/CIR-FILEXFILL-HOUSE-PT`, all with the same `1 33`
//! header and `61 71` trailer. With only one opcode value in the corpus its
//! arithmetic cannot be pinned, so the component count is read off the body
//! instead of computed from the opcode — an unexpected header, a stray code, or
//! a trailing word no one read still yields `None` and lets the caller fall back
//! to `DIR`.
//!
//! Getting this wrong is not subtle: falling back to `DIR` put the hose of
//! `/CIR-FILEXFILL-HOUSE-200` on the template default `+Y`, 820 mm outside the
//! housing E3D draws it in.

/// Closes the specification. Outside the range any direction code can take.
const TERMINATOR: u32 = 61;
/// Word 2 of every sampled specification. Word 1 is 5 or 6 and does not change
/// what E3D prints — `16 5 2 22 …` and `16 6 2 22 …` print the same text.
const HEADER_WORD: u32 = 2;
const LEADING_WORDS: [u32; 2] = [5, 6];
/// The opcode is this plus the number of directions that follow.
const OPCODE_BASE: u32 = 20;
/// Direction codes count from here, in pairs of axis and reversed axis.
const FIRST_DIRECTION: u32 = 11;
const DIRECTIONS: &[&str] = &["X", "-X", "Y", "-Y", "Z", "-Z"];
/// Opcode of the component (`X a Y b Z c`) form; see the module header.
const COMPONENT_OPCODE: u32 = 52;
/// The two words every sampled component specification puts after its opcode.
const COMPONENT_HEADER: [u32; 2] = [1, 33];
/// The word the component form puts behind [`TERMINATOR`].
const COMPONENT_END: u32 = 71;

fn direction_name(code: u32) -> Option<&'static str> {
    DIRECTIONS
        .get(usize::try_from(code.checked_sub(FIRST_DIRECTION)?).ok()?)
        .copied()
}

enum ParsedDirection<'a> {
    Turns {
        first: u32,
        segments: Vec<(&'a [u32], u32)>,
    },
    Components(Vec<(u32, &'a [u32])>),
}

fn parse_direction(words: &[u32]) -> Option<ParsedDirection<'_>> {
    let [declared, leading, HEADER_WORD, opcode, body @ ..] = words else {
        return None;
    };
    if *declared as usize != words.len() || !LEADING_WORDS.contains(leading) {
        return None;
    }
    if *opcode == COMPONENT_OPCODE {
        let mut rest = body.strip_prefix(&COMPONENT_HEADER)?;
        rest = rest.strip_suffix(&[TERMINATOR, COMPONENT_END])?;
        let mut components = Vec::new();
        while let Some((&code, tail)) = rest.split_first() {
            direction_name(code)?;
            let length = usize::try_from(*tail.first()?).ok()?;
            let program = tail.get(..length)?;
            components.push((code, program));
            rest = tail.get(length..)?;
        }
        return Some(ParsedDirection::Components(components));
    }

    let turns = usize::try_from(opcode.checked_sub(OPCODE_BASE)?.checked_sub(1)?).ok()?;
    let (&TERMINATOR, body) = body.split_last()? else {
        return None;
    };
    let (first, mut rest) = body.split_first()?;
    direction_name(*first)?;
    let mut segments = Vec::with_capacity(turns);
    for _ in 0..turns {
        let length = usize::try_from(*rest.first()?).ok()?;
        let program = rest.get(..length)?;
        rest = rest.get(length..)?;
        let (next, tail) = rest.split_first()?;
        direction_name(*next)?;
        segments.push((program, *next));
        rest = tail;
    }
    rest.is_empty().then_some(ParsedDirection::Turns {
        first: *first,
        segments,
    })
}

fn program_i32(words: &[u32]) -> Vec<i32> {
    words.iter().map(|word| *word as i32).collect()
}

/// Render a direction specification the way E3D's `Q` command does.
pub fn render(words: &[u32]) -> Option<String> {
    match parse_direction(words)? {
        ParsedDirection::Turns { first, segments } => {
            let first_name = direction_name(first)?;
            // Only a leading reversed axis is announced.
            let mut out = match first_name.starts_with('-') {
                true => format!("AXIS {first_name}"),
                false => first_name.to_string(),
            };
            for (program, next) in segments {
                let program = program_i32(program);
                out.push(' ');
                out.push_str(&crate::record::catalogue_pml::render(&program)?);
                out.push(' ');
                out.push_str(direction_name(next)?);
            }
            Some(out)
        }
        ParsedDirection::Components(components) => {
            if components.is_empty() {
                return None;
            }
            let mut parts = Vec::with_capacity(components.len() * 2);
            for (code, program) in components {
                let program = program_i32(program);
                parts.push(direction_name(code)?.to_string());
                parts.push(crate::record::catalogue_pml::render(&program)?);
            }
            Some(parts.join(" "))
        }
    }
}

fn direction_vector(code: u32) -> Option<[f64; 3]> {
    Some(match code {
        11 => [1.0, 0.0, 0.0],
        12 => [-1.0, 0.0, 0.0],
        13 => [0.0, 1.0, 0.0],
        14 => [0.0, -1.0, 0.0],
        15 => [0.0, 0.0, 1.0],
        16 => [0.0, 0.0, -1.0],
        _ => return None,
    })
}

/// Evaluate a stored PTCD specification to a unit direction vector.
///
/// Core's DORTXT evidence shows opcodes 21/22/23 are one/two/three-axis
/// direction chains. Each PML expression is an angle in degrees rotating the
/// current direction toward the next named axis.
pub fn direction(
    words: &[u32],
    env: &dyn crate::record::catalogue_eval::ParamEnv,
) -> Option<[f64; 3]> {
    match parse_direction(words)? {
        ParsedDirection::Turns { first, segments } => {
            let mut vector = direction_vector(first)?;
            for (program, next) in segments {
                let program = program_i32(program);
                // `dopelib/DPEVAN` -> `EXEVRU`: no `EXFAST` fast path, so a parameter
                // the instance does not have fails the angle (and with it the
                // direction) even when the program is a bare `( ATTRIB DESP[1 ] )`.
                // Unit 35 (degrees). A distance-typed `RPRO` / `DESP` cannot convert
                // and the whole direction fails — `DPARAM` then uses +Y.
                let angle = crate::record::catalogue_pml::evaluate_direction_angle(&program, env)?
                    .to_radians();
                if !angle.is_finite() {
                    return None;
                }
                let next = direction_vector(next)?;
                vector = [
                    vector[0] * angle.cos() + next[0] * angle.sin(),
                    vector[1] * angle.cos() + next[1] * angle.sin(),
                    vector[2] * angle.cos() + next[2] * angle.sin(),
                ];
                let length =
                    (vector[0] * vector[0] + vector[1] * vector[1] + vector[2] * vector[2]).sqrt();
                if length <= 0.0 || !length.is_finite() {
                    return None;
                }
                vector = [vector[0] / length, vector[1] / length, vector[2] / length];
            }
            Some(vector)
        }
        ParsedDirection::Components(components) => {
            let mut vector = [0.0f64; 3];
            for (code, program) in components {
                let axis = direction_vector(code)?;
                let program = program_i32(program);
                // Same `dopelib` route as the turn angles: `EXEVRU`, no fast path.
                let scale = crate::record::catalogue_pml::evaluate_words_full(&program, env)?;
                if !scale.is_finite() {
                    return None;
                }
                for (component, unit) in vector.iter_mut().zip(axis) {
                    *component += unit * scale;
                }
            }
            let length =
                (vector[0] * vector[0] + vector[1] * vector[1] + vector[2] * vector[2]).sqrt();
            (length > 0.0 && length.is_finite())
                .then(|| [vector[0] / length, vector[1] / length, vector[2] / length])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::catalogue_eval::MapParamEnv;

    /// AMS7999 `/NPDG03-A` P9 stores `X ( ATTRIB DESP[2] ) Z` in this exact
    /// opcode-22 byte sequence.  A zero design parameter is still a resolved
    /// zero-degree turn, not an unresolved direction.
    #[test]
    fn evaluates_ams7999_desp_point_direction() {
        let words = [
            24,
            5,
            2,
            22,
            11,
            17,
            1,
            101,
            6,
            0,
            0,
            1_073_742_848,
            0,
            0,
            106,
            2,
            860_359,
            u32::MAX,
            u32::MAX,
            0,
            1601,
            1701,
            15,
            61,
        ];
        let env = MapParamEnv::new().set_attribute("DESP[2]", 0.0);
        let program: Vec<i32> = words[5..22].iter().map(|word| *word as i32).collect();
        assert_eq!(
            crate::record::catalogue_pml::render(&program).as_deref(),
            Some("( ATTRIB DESP[2 ] )")
        );
        assert_eq!(direction(&words, &env), Some([1.0, 0.0, 0.0]));
    }

    /// The same `X ( ATTRIB DESP[2] ) Z` on an instance that has no `DESP[2]`
    /// is **unresolved**, not a zero-degree turn. The bare `( ATTRIB DESP[2 ] )`
    /// is a program `exppdms/EXFAST` would read as 0 — as a catalogue attribute
    /// it does (`pplib/YPARUN`) — but `dopelib/DPEVAN` evaluates direction
    /// angles through `EXEVRU` alone, where the missing parameter is error 223.
    /// ams7999 `/1WCC318VN` PTCA 4–7 (`E ( ATTRIB DESP[1 ] ) N`, valve with no
    /// `DESP`): E3D logs `unable to evaluate … PTCD` with no `out of range`
    /// line and draws the actuator along the `DPARAM` fallback +Y, not along
    /// the +X a 0-degree reading gives.
    #[test]
    fn a_missing_parameter_in_a_turn_angle_is_unresolved_not_zero_degrees() {
        let words = [
            24,
            5,
            2,
            22,
            11,
            17,
            1,
            101,
            6,
            0,
            0,
            1_073_742_848,
            0,
            0,
            106,
            2,
            860_359,
            u32::MAX,
            u32::MAX,
            0,
            1601,
            1701,
            15,
            61,
        ];
        let program: Vec<i32> = words[5..22].iter().map(|word| *word as i32).collect();
        assert_eq!(
            crate::record::catalogue_pml::evaluate_words(&program, &MapParamEnv::new()),
            Some(0.0),
            "as an attribute the fast path reads the hole as 0"
        );
        assert_eq!(direction(&words, &MapParamEnv::new()), None);
        assert_eq!(
            direction(&words, &MapParamEnv::new().set_attribute("DESP[2]", 90.0))
                .map(|d| d.map(|c| (c * 1e9).round() / 1e9)),
            Some([0.0, 0.0, 1.0])
        );
    }

    /// SLYK `/CIR-FILEXFILL-HOUSE-PT` P5 stores `X ( 0.7 * ATTRIB RPRO LENG )
    /// Y ( ATTRIB RPRO OFFY ) Z ( ATTRIB RPRO OFFZ )` in the component form.
    /// With the hose run straight (both offsets zero) it is the housing axis;
    /// the turn-form reader could not read it at all and the caller fell back to
    /// `DIR`, which is `+Y` on every template.
    #[test]
    fn evaluates_slyk_component_form_direction() {
        let words = [
            49, 5, 2, 52, 1, 33, 11, 18, 1, 101, 6, 419_430, 1_717_986_919, 1_073_742_846, 0, 0,
            106, 2, 840_258, 1, 1, 679_575, 1601, 1701, 804, 13, 10, 1, 106, 2, 840_258, 1, 1,
            1_028_067, 1601, 1701, 15, 10, 1, 106, 2, 840_258, 1, 1, 1_047_750, 1601, 1701, 61, 71,
        ];
        assert_eq!(
            render(&words).as_deref(),
            Some("X ( 0.7 * ATTRIB RPRO LENG ) Y ( ATTRIB RPRO OFFY ) Z ( ATTRIB RPRO OFFZ )")
        );
        let straight = MapParamEnv::new()
            .set_attribute("RPRO LENG", 1800.0)
            .set_attribute("RPRO OFFY", 0.0)
            .set_attribute("RPRO OFFZ", 0.0);
        assert_eq!(direction(&words, &straight), Some([1.0, 0.0, 0.0]));

        // A hose that does rise leans by exactly the stored offsets: the three
        // components are summed, not chained as turns.
        let offset = MapParamEnv::new()
            .set_attribute("RPRO LENG", 1000.0)
            .set_attribute("RPRO OFFY", 700.0)
            .set_attribute("RPRO OFFZ", 0.0);
        let leaning = direction(&words, &offset).expect("offsets still resolve");
        let diagonal = std::f64::consts::FRAC_1_SQRT_2;
        assert!((leaning[0] - diagonal).abs() < 1e-3, "{leaning:?}");
        assert!((leaning[1] - diagonal).abs() < 1e-3, "{leaning:?}");
        assert_eq!(leaning[2], 0.0);
    }

    /// The component form is all-or-nothing: a header, an axis code, or a
    /// trailer that is not the sampled one leaves the caller on `DIR`.
    #[test]
    fn a_malformed_component_specification_resolves_to_nothing() {
        let env = MapParamEnv::new().set_attribute("RPRO LENG", 1800.0);
        // `1 33` header replaced.
        assert_eq!(
            direction(&[12, 5, 2, 52, 1, 34, 11, 5, 1, 101, 6, 61], &env),
            None
        );
        // Missing the `71` the component form puts behind the terminator.
        assert_eq!(direction(&[11, 5, 2, 52, 1, 33, 11, 4, 1, 101, 61], &env), None);
        // A code that is not one of the six named axes.
        assert_eq!(
            direction(&[12, 5, 2, 52, 1, 33, 17, 4, 1, 101, 61, 71], &env),
            None
        );
    }

    /// Both `Ptcdirection` rows of the 2026-08-26 TTY sample and the shapes
    /// the 2026-08-27 capture added, against E3D's own text.
    #[test]
    fn renders_sampled_directions_the_way_e3d_does() {
        let cases: &[(&[u32], &str)] = &[
            // A bare axis, in both header spellings.
            (&[6, 5, 2, 21, 15, 61], "Z"),
            (&[6, 5, 2, 21, 16, 61], "AXIS -Z"),
            (&[6, 6, 2, 21, 11, 61], "X"),
            (&[6, 6, 2, 21, 12, 61], "AXIS -X"),
            // One turn. All six codes appear at one end or the other.
            (
                &[16, 5, 2, 22, 11, 9, 1, 101, 6, 23040, 0, 6, 0, 6, 15, 61],
                "X ( 45 ) Z",
            ),
            (
                &[16, 5, 2, 22, 11, 9, 1, 101, 6, 23040, 0, 5, 0, 6, 13, 61],
                "X ( 22.5 ) Y",
            ),
            (
                &[16, 5, 2, 22, 11, 9, 1, 101, 6, 23040, 0, 6, 0, 6, 14, 61],
                "X ( 45 ) -Y",
            ),
            (
                &[16, 5, 2, 22, 13, 9, 1, 101, 6, 23040, 0, 6, 0, 6, 12, 61],
                "Y ( 45 ) -X",
            ),
            (
                &[16, 5, 2, 22, 12, 9, 1, 101, 6, 23040, 0, 6, 0, 6, 15, 61],
                "AXIS -X ( 45 ) Z",
            ),
            (
                &[16, 5, 2, 22, 14, 9, 1, 101, 6, 23040, 0, 6, 0, 6, 12, 61],
                "AXIS -Y ( 45 ) -X",
            ),
            (
                &[16, 6, 2, 22, 11, 9, 1, 101, 6, 23040, 0, 6, 0, 6, 13, 61],
                "X ( 45 ) Y",
            ),
            // The double-flagged number shape, and a fraction of a degree.
            (
                &[
                    16, 5, 2, 22, 11, 9, 1, 101, 6, 1966080, 0, 1073742853, 0, 6, 16, 61,
                ],
                "X ( 120 ) -Z",
            ),
            (
                &[
                    16, 5, 2, 22, 11, 9, 1, 101, 6, 30719, 22720, 5, 0, 6, 13, 61,
                ],
                "X ( 29.999701 ) Y",
            ),
            // Two turns.
            (
                &[
                    26, 5, 2, 23, 13, 9, 1, 101, 6, 23040, 0, 6, 0, 6, 12, 9, 1, 101, 6, 23040, 0,
                    6, 0, 6, 15, 61,
                ],
                "Y ( 45 ) -X ( 45 ) Z",
            ),
            (
                &[
                    26, 5, 2, 23, 11, 9, 1, 101, 6, 23040, 0, 6, 0, 6, 13, 9, 1, 101, 6, 17920,
                    1664, 6, 0, 6, 15, 61,
                ],
                "X ( 45 ) Y ( 35.000099 ) Z",
            ),
            // A turn through a whole formula rather than a fixed angle.
            (
                &[
                    56, 5, 2, 22, 12, 49, 1, 101, 6, 1048576, 0, 1073742849, 0, 6, 106, 2, 564289,
                    4294967295, 4294967295, 0, 1601, 1701, 101, 6, 0, 0, 1073742848, 0, 6, 106, 2,
                    564289, 4294967295, 4294967295, 0, 1601, 1701, 101, 6, 1835008, 0, 1073742849,
                    0, 6, 106, 2, 564289, 4294967295, 4294967295, 0, 1601, 1701, 802, 907, 16, 61,
                ],
                "AXIS -X ( ATANT ( ATTRIB PARA[4 ] , ATTRIB PARA[2 ] + ATTRIB PARA[7 ] ) ) -Z",
            ),
            (
                &[
                    64, 5, 2, 22, 13, 57, 1, 101, 6, 1048576, 0, 1073742849, 0, 6, 106, 2, 564289,
                    4294967295, 4294967295, 0, 1601, 1701, 101, 6, 0, 0, 1073742848, 0, 6, 106, 2,
                    564289, 4294967295, 4294967295, 0, 1601, 1701, 101, 6, 1887436, 3435973837,
                    1073742847, 0, 6, 101, 6, 1835008, 0, 1073742849, 0, 6, 106, 2, 564289,
                    4294967295, 4294967295, 0, 1601, 1701, 804, 803, 907, 16, 61,
                ],
                "Y ( ATANT ( ATTRIB PARA[4 ] , ATTRIB PARA[2 ] - 1.8 * ATTRIB PARA[7 ] ) ) -Z",
            ),
        ];
        for (words, expected) in cases {
            assert_eq!(render(words).as_deref(), Some(*expected), "{words:?}");
        }
    }

    #[test]
    fn declines_what_it_does_not_model() {
        // A length that does not match the words.
        assert_eq!(render(&[7, 5, 2, 21, 15, 61]), None);
        // No terminator.
        assert_eq!(render(&[5, 5, 2, 21, 15]), None);
        // A direction code outside the six.
        assert_eq!(render(&[6, 5, 2, 21, 17, 61]), None);
        assert_eq!(render(&[6, 5, 2, 21, 10, 61]), None);
        // An opcode that counts more directions than the body holds.
        assert_eq!(render(&[6, 5, 2, 22, 15, 61]), None);
        // An opcode that counts fewer, leaving words no one read.
        assert_eq!(
            render(&[16, 5, 2, 21, 11, 9, 1, 101, 6, 23040, 0, 6, 0, 6, 15, 61]),
            None
        );
        // A turn whose expression this cannot read stops the whole chain.
        assert_eq!(
            render(&[16, 5, 2, 22, 11, 9, 1, 999, 6, 23040, 0, 6, 0, 6, 15, 61]),
            None
        );
        assert_eq!(render(&[]), None);
        // A catalogue tuple and a point list must not be claimed here.
        assert_eq!(render(&[4, 40, 1, 2, 0]), None);
        assert_eq!(render(&[0, 3, 1000]), None);
    }

    #[test]
    fn evaluates_turns_in_degrees() {
        let env = crate::record::catalogue_eval::MapParamEnv::new();
        let words = [16, 5, 2, 22, 11, 9, 1, 101, 6, 23040, 0, 6, 0, 6, 15, 61];
        let got = direction(&words, &env).expect("X 45 Z");
        let root_half = 0.5_f64.sqrt();
        assert!((got[0] - root_half).abs() < 1.0e-12, "{got:?}");
        assert!(got[1].abs() < 1.0e-12, "{got:?}");
        assert!((got[2] - root_half).abs() < 1.0e-12, "{got:?}");
    }
}

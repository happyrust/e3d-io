use super::gtoref::component_of;
use super::pod::plausible_pipe_outside_diameter;
use super::rpro::{design_property_value, RowFormula};
use super::*;
use crate::record::catalogue_eval::{ExpressionForm, MapParamEnv, ParamEnvHook, ParamEnvOverlay};
use crate::record::catalogue_pml::{evaluate_words, evaluate_words_full, render};
use crate::refno::RefNo;

    /// 没有宿主时，每一条路都得答「不知道」。
    ///
    /// 这条钉的是本模块唯一真正危险的失效模式：答不上的时候返回 0。0 是一个
    /// 合法的距离、一个合法的通径，下游分不出它是「这里就是 0」还是「没问出
    /// 来」，几何照样建、报告照样绿，错要到看图的人觉得哪里不对时才发现。
    #[test]
    fn an_empty_environment_answers_nothing_rather_than_zero() {
        let env = DbElementParamEnv::new(None, None);

        assert_eq!(env.param(1), None);
        assert_eq!(env.iparam(1), None);
        assert_eq!(env.design_dimension(3), None);
        assert_eq!(env.attribute_number(&AttribRef::named("ANGL")), None);
        // 板厚要爬到面板才问得到：没有设计件就爬不了，同样不是 0。
        assert_eq!(
            env.attribute_number(&AttribRef::named(PANEL_LOOP_HEIGHT)),
            None
        );
        assert_eq!(
            env.attribute_number(&AttribRef::subscripted("PARA", 1.0)),
            None
        );
        assert_eq!(
            env.attribute_number(&AttribRef {
                name: DESIGN_PROPERTY,
                subscript: None,
                qualifier: Some("TLEN"),
                owner_chain: &[],
            }),
            None
        );
    }

    /// 板厚认的面板名单与 noun 目录对得上：硬类型是 PANEL 的 noun 就是 [`PANEL_HARD_NOUNS`] 这几个，
    /// 硬类型是 PLOOP 的只有 [`PANEL_LOOP`]。名字按 `element_type()` 交出来的写法比（由 noun 的散列
    /// 解出来），因为爬属主链时比的就是它。目录换版本、多出一个硬类型是 PANEL 的 noun 时这条会红。
    #[test]
    fn the_panels_lohe_stops_at_are_the_nouns_whose_hard_type_is_panel() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/schema/e3d31/catalog/noun_layout.json"
        );
        let text = std::fs::read_to_string(path).expect("the schema pack's noun layout reads");
        let nouns: Vec<serde_json::Value> =
            serde_json::from_str(&text).expect("the noun layout is a list of nouns");
        let with_hard_type = |hard: &str| {
            let mut names: Vec<String> = nouns
                .iter()
                .filter(|noun| noun["hard"] == hard)
                .map(|noun| {
                    let hash = noun["hash"].as_u64().expect("a noun carries its hash");
                    crate::db_element::noun_name(u32::try_from(hash).expect("a 32-bit hash"))
                })
                .collect();
            names.sort();
            names
        };

        let mut panels = PANEL_HARD_NOUNS.map(str::to_string).to_vec();
        panels.sort();
        assert_eq!(with_hard_type("PANEL"), panels);
        assert_eq!(with_hard_type("PLOOP"), [PANEL_LOOP]);
    }

    /// `PARAM n` 是 1 起的，0 和负数不是「第一个」。
    ///
    /// `GATPAR` 越界报 223 号错。这里没有目录件可问，但下标先于取值算：
    /// 0 与负数在拿到数组之前就该被判掉，不该悄悄折成 `PARA[1]`。
    #[test]
    fn a_parameter_index_below_one_is_out_of_range() {
        let env = DbElementParamEnv::new(None, None);
        assert_eq!(env.param(0), None);
        assert_eq!(env.param(-1), None);
    }

    /// Core3D `ANFIND` widens both range ends by exactly 0.001.  This is
    /// important at nominal catalogue boundaries such as PBOR 100/100.001.
    #[test]
    fn selection_ranges_use_core_anfinds_inclusive_tolerance() {
        assert!(selection_range_contains(15.0, 100.0, 14.999));
        assert!(selection_range_contains(15.0, 100.0, 100.001));
        assert!(!selection_range_contains(15.0, 100.0, 14.9989));
        assert!(!selection_range_contains(15.0, 100.0, 100.0011));
    }

    /// `CPAR` 走的是 `PARA` 那条索引路：没有宿主时同样答不上，而不是 0。
    /// 越界与非整数下标沿用 `PARA` 的判法（下面两条测试）。
    #[test]
    fn catalogue_params_without_hosts_answer_nothing() {
        let env = DbElementParamEnv::new(None, None);
        assert_eq!(
            env.attribute_number(&AttribRef::subscripted(CATALOGUE_PARAMS, 5.0)),
            None
        );
        assert_eq!(
            env.attribute_number(&AttribRef::subscripted(CATALOGUE_PARAMS, 0.0)),
            None
        );
    }

    /// 属主截面 / 连接对象的参数要有设计件才问得到：没有宿主时四个名字、四个元组波段都答不上，
    /// 不是 0（越界折 0 只在拿到了数组之后）。
    #[test]
    fn related_parameters_without_a_design_element_answer_nothing() {
        let env = DbElementParamEnv::new(None, None);
        for name in [
            OWNER_PARAMS,
            OWNER_DESIGN_PARAMS,
            ATTACHED_PARAMS,
            ATTACHED_DESIGN_PARAMS,
        ] {
            assert_eq!(
                env.attribute_number(&AttribRef::subscripted(name, 1.0)),
                None,
                "{name}"
            );
        }
        for array in [
            ParamArray::OPar,
            ParamArray::ODes,
            ParamArray::APar,
            ParamArray::ADes,
        ] {
            assert_eq!(env.parameter(array, 1), None, "{array:?}");
        }
        assert_eq!(related_array("OPAR"), Some(ParamArray::OPar));
        assert_eq!(related_array("ADES"), Some(ParamArray::ADes));
        assert_eq!(related_array("PARA"), None);
    }

    /// 调用方交进来的伪属性只答不带下标 / 限定词的那个名字，别的名字照旧答不上。
    #[test]
    fn a_derived_attribute_answers_its_plain_name_only() {
        let env = DbElementParamEnv::new(None, None).with_derived("AANGYZ", -14.481);
        assert_eq!(
            env.attribute_number(&AttribRef::named("AANGYZ")),
            Some(-14.481)
        );
        assert_eq!(env.attribute_number(&AttribRef::named("AANGXZ")), None);
        assert_eq!(
            env.attribute_number(&AttribRef::subscripted("AANGYZ", 1.0)),
            None
        );
    }

    /// 下标得是整数。`PARA[1.5]` 没有读法，截断成 `PARA[1]` 是编答案。
    #[test]
    fn a_fractional_subscript_is_not_an_index() {
        let env = DbElementParamEnv::new(None, None);
        assert_eq!(
            env.attribute_number(&AttribRef::subscripted("PARA", 1.5)),
            None
        );
    }

    /// 属主链形态（`ATTRIB NAMN OF PSPE OF PIPE`）还没取证，先一律不答。
    #[test]
    fn an_owner_chain_is_declined_whole() {
        let env = DbElementParamEnv::new(None, None);
        let owners = ["PSPE", "PIPE"];
        assert_eq!(
            env.attribute_number(&AttribRef {
                name: "NAMN",
                subscript: None,
                qualifier: None,
                owner_chain: &owners,
            }),
            None
        );
    }

    /// 没有宿主就没有字典，按键读 UDA 也得答「不知道」，不是 0。
    #[test]
    fn a_uda_key_without_hosts_answers_nothing() {
        let env = DbElementParamEnv::new(None, None);
        assert_eq!(env.uda_number(0x2652_AB52, Some(2.0)), None);
        assert_eq!(env.uda_number(0x2652_AB52, None), None);
    }

    /// UDA 值读成数的口径：标量整体（`[1]` 也是它自己），数组按 1 起下标，越界与
    /// 非整数下标、非数值形态一律答不上。
    #[test]
    fn a_uda_value_reads_as_a_number_only_where_it_is_one() {
        let sizes = DescriptorValue::RealArray(vec![675.0, 600.0]);
        assert_eq!(uda_value_number(&sizes, Some(1.0)), Some(675.0));
        assert_eq!(uda_value_number(&sizes, Some(2.0)), Some(600.0));
        assert_eq!(uda_value_number(&sizes, Some(3.0)), None);
        assert_eq!(uda_value_number(&sizes, Some(0.0)), None);
        assert_eq!(uda_value_number(&sizes, Some(1.5)), None);
        assert_eq!(
            uda_value_number(&sizes, None),
            None,
            "an array is not a number"
        );
        let scalar = DescriptorValue::Real(2800.0);
        assert_eq!(uda_value_number(&scalar, None), Some(2800.0));
        assert_eq!(uda_value_number(&scalar, Some(1.0)), Some(2800.0));
        assert_eq!(uda_value_number(&scalar, Some(2.0)), None);
        assert_eq!(uda_value_number(&DescriptorValue::Int(7), None), Some(7.0));
        assert_eq!(
            uda_value_number(&DescriptorValue::IntArray(vec![3, 4]), Some(2.0)),
            Some(4.0)
        );
        assert_eq!(
            uda_value_number(&DescriptorValue::Text("HP".into()), None),
            None
        );
        assert_eq!(uda_value_number(&DescriptorValue::Bool(true), None), None);
    }

    /// 深度闸关上之后，再深的一层直接答不上，而不是继续往下钻。
    #[test]
    fn the_depth_guard_closes_at_the_limit() {
        let env = DbElementParamEnv::new(None, None);
        env.depth.set(MAX_DEPTH);
        assert_eq!(env.nested(|| Some(1.0)), None);
        // 闸关掉之后深度不该被这次尝试改掉。
        assert_eq!(env.depth.get(), MAX_DEPTH);

        env.depth.set(MAX_DEPTH - 1);
        assert_eq!(env.nested(|| Some(1.0)), Some(1.0));
        assert_eq!(env.depth.get(), MAX_DEPTH - 1);
    }

    // ---- `RPRO`：`PPRO` 求不出取 `DPRO` ------------------------------------

    /// `( ATTRIB APAR[4 ] )`：垫板 `/End_Pad_for_Angle_75x10` 的 `XOFF` 行（886897 是 `APAR`）。
    const XOFF_PPRO: [i32; 17] = [
        17, 1, 101, 6, 32768, 0, 2, 0, 6, 106, 2, 886897, -1, -1, 0, 1601, 1701,
    ];
    /// `( ( ATTRIB PARA[1 ] - ATTRIB APAR[1 ] ) * 0.5 )`：同一张表的 `MWID` 行。
    const MWID_PPRO: [i32; 41] = [
        41, 1, 101, 6, 16384, 0, 1, 0, 6, 106, 2, 564289, -1, -1, 0, 1601, 1701, 101, 6, 16384, 0,
        1, 0, 6, 106, 2, 886897, -1, -1, 0, 1601, 1701, 803, 101, 6, 8192, 0, 1, 0, 6, 804,
    ];

    /// 行上的公式在夹具环境里求下来的结局，口径同 [`DbElementParamEnv::row_formula`]：
    /// 全量求值器，求不出就是 `Failed`。
    fn worked_out(words: &[i32], env: &MapParamEnv) -> RowFormula {
        match evaluate_words_full(words, env) {
            Some(value) => RowFormula::Value(value),
            None => RowFormula::Failed,
        }
    }

    /// `PPRO` 写了公式而求不出，取同行的 `DPRO`——Core3D `desgetattlib/GATCPR` 的次序。
    ///
    /// 垫板挂在没有接梁的主关节上（`CREF` 为空），连接对象的参数 `APAR` 没有。`GATCPR` 调的是
    /// 全量求值器，取不到的参数是错；走 `YPARUN` 的快路它会读成 0，公式照样出数，`DPRO`
    /// 就轮不到了——E3D 画出来的是 `DPRO` 的 28.2 与 `PARA[3]` 的 10，不是 0 与 37.5。
    #[test]
    fn a_stated_formula_that_cannot_be_worked_out_takes_the_row_default() {
        assert_eq!(render(&XOFF_PPRO).as_deref(), Some("( ATTRIB APAR[4 ] )"));
        assert_eq!(
            render(&MWID_PPRO).as_deref(),
            Some("( ( ATTRIB PARA[1 ] - ATTRIB APAR[1 ] ) * 0.5 )")
        );
        // 目录件 `PARA[1] = 75`、`PARA[3] = 10`；没有 `APAR`。
        let env = MapParamEnv::new()
            .set_attribute("PARA[1]", 75.0)
            .set_attribute("PARA[3]", 10.0);

        // 快路上的读法：正是原来顶在 `DPRO` 前面的那两个数。
        assert_eq!(evaluate_words(&XOFF_PPRO, &env), Some(0.0));
        assert_eq!(evaluate_words(&MWID_PPRO, &env), Some(37.5));
        // `GATCPR` 的读法：求不出。
        assert_eq!(worked_out(&XOFF_PPRO, &env), RowFormula::Failed);
        assert_eq!(worked_out(&MWID_PPRO, &env), RowFormula::Failed);

        // 求不出就取 `DPRO`；这一行有公式，`PURP` 指的源不问。
        let never = || -> Option<f64> { panic!("有公式的行不问 PURP 的源") };
        assert_eq!(
            design_property_value(RowFormula::Failed, never, || Some(28.200001)),
            Some(28.200001)
        );
        // `DPRO` 也答不上，这个键就没有值——不拿 0 充数。
        assert_eq!(
            design_property_value(RowFormula::Failed, never, || None),
            None
        );
    }

    /// `PPRO` 求得出时就是它，`DPRO` 与 `PURP` 的源都不看。
    #[test]
    fn a_stated_formula_that_works_out_never_reads_the_default() {
        // 同一只垫板接上了梁，`APAR` 有了（数是夹具里随手取的）。
        let env = MapParamEnv::new()
            .set_attribute("PARA[1]", 75.0)
            .set_attribute("APAR[1]", 55.0)
            .set_attribute("APAR[4]", 15.5);
        assert_eq!(worked_out(&XOFF_PPRO, &env), RowFormula::Value(15.5));
        assert_eq!(worked_out(&MWID_PPRO, &env), RowFormula::Value(10.0));

        let never = || -> Option<f64> { panic!("PPRO 求出来了，别的都不该问") };
        assert_eq!(
            design_property_value(RowFormula::Value(15.5), never, never),
            Some(15.5)
        );
        // 求出来的 0 也是值，不是「没求出」。
        assert_eq!(
            design_property_value(RowFormula::Value(0.0), never, never),
            Some(0.0)
        );
    }

    /// `PPRO` 没有公式的行：先问 `PURP` 指的源，源答不上才取 `DPRO`。
    #[test]
    fn a_row_without_a_formula_asks_its_source_before_the_default() {
        assert_eq!(
            design_property_value(
                RowFormula::Absent,
                || Some(1500.0),
                || panic!("源答上了，不该再看 DPRO")
            ),
            Some(1500.0)
        );
        assert_eq!(
            design_property_value(RowFormula::Absent, || None, || Some(230.0)),
            Some(230.0)
        );
        assert_eq!(
            design_property_value(RowFormula::Absent, || None, || None),
            None
        );
    }

    // ---- `POD`：外径的合理性上界 -------------------------------------------

    /// 外径的合理性上界挡掉的是「未解析编码落进实数格」，不是真实的粗管子。
    ///
    /// 语料里那一格真的会出现：`aps250179` 的 `SCOM /TUBI/150` 存着
    /// `PARA = [150, 35, 726491, 100]`——`726491` 是没解完的 refno 编码，落在第 3 格
    /// 只是运气。`PARA` 的哪一格是哪个尺寸由目录件自己的 `DTRE` 决定，换一只目录件
    /// 就可能落到第 2 格（`POD` 读的那格）。只判 `> 0` 会把这类值当合法外径放过去，
    /// `POD` 于是大出三个数量级，整件图元飞出模型。
    #[test]
    fn an_outside_diameter_is_bounded_above() {
        // 真实规格：DN40 / DN100 / DN150 / DN200 / DN300 的外径，以及顶到 DN3000。
        for value in [48.3, 114.3, 168.28, 219.08, 323.85, 3238.5] {
            assert!(
                plausible_pipe_outside_diameter(value),
                "{value} 是一个真实外径"
            );
        }
        // 垃圾：未解析编码、负数、零、非有限值，以及刚好卡在上界上的。
        for value in [
            726_491.0,
            -114.3,
            0.0,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            MAX_PIPE_OUTSIDE_DIAMETER,
            MAX_PIPE_OUTSIDE_DIAMETER + 1.0,
        ] {
            assert!(
                !plausible_pipe_outside_diameter(value),
                "{value} 不该被当成管外径"
            );
        }
    }

    fn tube_diameter(env: &DesignHostParamEnv<'_>) -> Option<f64> {
        match env.pipe_outside_diameter_diagnostic() {
            Some(PipeOutsideDiameterAnswer::Tube(trace)) => Some(trace.value),
            _ => None,
        }
    }

    /// 没有设计件就没有 `POD` 的链：诊断回 `None`，表达式那一格照旧是 0。
    #[test]
    fn pod_has_no_chain_without_a_design_element() {
        let env = DbElementParamEnv::new(None, None);
        assert_eq!(tube_diameter(&env), None);
        assert_eq!(env.pipe_outside_diameter_diagnostic(), None);
        assert_eq!(env.pipe_outside_diameter_miss(), None);
        assert_eq!(
            env.attribute_number(&AttribRef::named(PIPE_OUTSIDE_DIAMETER)),
            Some(0.0),
            "不在实例上下文里，表达式按 0 继续"
        );
        assert_eq!(
            env.pipe_outside_diameter_miss(),
            None,
            "没有设计件不是「管没取到」，不记账"
        );
    }

    /// 规格引用落在表项上时，跟着 `PRTREF` 走到零件、再跟 `CATR` 走到目录件，不停在表项上。
    ///
    /// `aps250176` 带规格的路由节点 `/CWAY-AREA03-POWER_B1-RNODE-002`：
    ///
    /// ```text
    /// RNODE 2013286720/368
    ///   SPRE = 15213/473536   TABITE /CABLEWAY_REPRESENTATION.MAIN_TABITE
    ///     PRTREF → 15213/473530   GPART /CABLEWAY_REPRE_MAIN_GPART
    ///       CATR → 15213/473525   SCOM /CABLEWAY_REPRESENTATION.MAIN_SCOM
    /// ```
    ///
    /// 表项的 noun 在库里是六个字的 `TABITE`。这一臂写成全称 `TABITEM` 的时候从没命中，
    /// 链停在表项上、把表项当成了目录件。
    #[test]
    fn a_table_item_is_followed_through_to_the_catalogue_component() {
        let Some(set) = probe_set(&[("aps250176_0001", "DESI")]) else {
            return;
        };
        let node = set.element(RefNo::new(2_013_286_720, 368));
        assert_eq!(node.element_type().unwrap(), "RNODE");
        let spec = node.get_element("SPRE").unwrap().expect("这只节点带 SPRE");
        assert_eq!(spec.element_type().unwrap(), "TABITE");

        let component = component_of(&node).expect("表项 → 零件 → 目录件");
        assert_eq!(component.noun_name().as_deref(), Some("SCOM"));
        assert_eq!(component.refno(), RefNo::new(15_213, 473_525));
    }

    // ---- `POD`：`LSTU` 优先、`COMPRE` 回退（真库）--------------------------

    /// 设计件没有 `LSTU` 时，`COMPRE` 那一跳把 `POD` 接回目录件。
    ///
    /// 三只样本都在本机的 `aps250104` 上，`COMPRE` 的目标在 `aps250132`、目录件在
    /// `acp7000`——**两个库都与设计件不同**，跨库那一跳正是这条回退的全部意义。
    ///
    /// 钉的数值是 `PARA[2]`（`get(1)`），不是外径：形态 A 的目录件
    /// `/AAPA1A0NN` 里 `PARA[2] = 114.3` 是「端面到中心」，`OUTSIDE DIAM` 在
    /// `PARA[4] = 100`。换槽位是下一步的事，这一步只证明链走通了。
    #[test]
    fn pod_falls_back_to_compre_when_the_design_has_no_lstu() {
        let Some(set) = probe_set(&[("aps250104_0001", "DESI")]) else {
            return;
        };

        // 形态 A：`ANCI /PS-01-00229.1` 没有 `LSTU`。
        // `COMPRE = 2013286676/1759`（dbno 250132 的 `ELBO`）
        //   → 那只 `ELBO` 的 `LSTU = 15192/235104`（`SPCO /A1A/PA100`）
        //   → `CATR` → `SCOM /AAPA1A0NN`，`PARA = [100, 114.3, 533486]`。
        let design = set.element(RefNo::new(2_013_286_648, 1256));
        assert_eq!(design.element_type().unwrap(), "ANCI");
        assert_eq!(
            probe_ref(&design, "LSTU"),
            None,
            "ANCI 的模板里根本没有 LSTU（`has_attribute` 为假，不是 unset）"
        );
        assert_eq!(
            design.get_ref(COMPONENT_REFERENCE).unwrap(),
            Some(RefNo::new(2_013_286_676, 1759)),
            "COMPRE 指向设计库 250132 里的那只 ELBO"
        );

        let env = DbElementParamEnv::new(Some(design), None);
        assert_eq!(
            tube_diameter(&env),
            Some(114.3),
            "COMPRE → ELBO → LSTU → SCOM /AAPA1A0NN 的 PARA[2]"
        );
        let trace = tube_of(&env);
        assert_eq!(trace.source, COMPONENT_REFERENCE, "走的是 COMPRE 不是 LSTU");
        assert_eq!(trace.via, "LSTU", "形态 A 在目标自己的 LSTU 上接住");
        assert_eq!(trace.component, RefNo::new(15_192, 228_635));
        assert_eq!(trace.value, 114.3);
        assert_eq!(
            env.attribute_number(&AttribRef::named(PIPE_OUTSIDE_DIAMETER)),
            Some(114.3),
            "`ATTRIB POD` 也走这条链"
        );

        // 形态 B：`COMPRE` 指向一只 `BRAN`，`BRAN` 没有 `LSTU`，外径挂在 `HSTU` 上。
        // 细项由 `pod_falls_back_to_hstu_when_the_compre_target_is_a_bran` 钉住，
        // 这里只确认两只样本不互相串味：形态 A 的 `via` 是 `LSTU`，形态 B 是 `HSTU`。
        let branch = set.element(RefNo::new(2_013_286_648, 1016));
        assert_eq!(branch.element_type().unwrap(), "ANCI");
        assert_eq!(probe_ref(&branch, "LSTU"), None);
        assert_eq!(
            branch.get_ref(COMPONENT_REFERENCE).unwrap(),
            Some(RefNo::new(2_013_286_676, 1941)),
            "COMPRE 指向那只 BRAN /300-A-42/B1"
        );
        let env = DbElementParamEnv::new(Some(branch), None);
        assert_eq!(
            tube_diameter(&env),
            Some(323.85),
            "形态 B：BRAN → HSTU → SPCO → CATR → SCOM /AAPA1A0WW 的 PARA[2]"
        );
        let trace = tube_of(&env);
        assert_eq!(trace.source, COMPONENT_REFERENCE);
        assert_eq!(trace.via, "HSTU");
    }

    /// 形态 B：`COMPRE` 的目标是一只没有 `LSTU` 的 `BRAN`，外径挂在它的 `HSTU` 上。
    ///
    /// 实测链路（2026-11-10，`aps250104` / `aps250132` / `acp7000`）：
    ///
    /// ```text
    /// ANCI 2013286648/1016  (/PS-01-00194.1)
    ///   COMPRE = 2013286676/1941   BRAN /300-A-42/B1
    ///     HBOR = 300.0  TBOR = 300.0     ← 公称口径，不是外径
    ///     HSTU = 15192/229429
    ///       → SPCO /A3B/PA300 → CATR 15192/228639
    ///         → SCOM /AAPA1A0WW (GTYP = TUBE)
    ///           PARA = [300.0, 323.85, 533486.0]   PARA[2] = 323.85 = DN300 外径
    /// ```
    ///
    /// `0.5 × 323.85 = 161.925` 正是实测的 `dz = 161.92`；同库
    /// `/PS-01-00217.4`（`COMPRE = 2013286676/1757`，`BRAN /100-A-18/B1`）的
    /// `dz = 57.15` 要的则是 `PARA[2] = 114.3`。
    ///
    /// 钉的仍是 `get(1)`（第 2 格）——槽位这一步不动。
    #[test]
    fn pod_falls_back_to_hstu_when_the_compre_target_is_a_bran() {
        let Some(set) = probe_set(&[("aps250104_0001", "DESI")]) else {
            return;
        };

        let design = set.element(RefNo::new(2_013_286_648, 1016));
        assert_eq!(design.element_type().unwrap(), "ANCI");
        assert_eq!(probe_ref(&design, "LSTU"), None);
        assert_eq!(
            design.get_ref(COMPONENT_REFERENCE).unwrap(),
            Some(RefNo::new(2_013_286_676, 1941)),
            "COMPRE 指向那只 BRAN /300-A-42/B1"
        );

        // 目标那只 BRAN 确实没有 LSTU，外径只能从 HSTU 走——这就是形态 B 的前提。
        let branch = set.element(RefNo::new(2_013_286_676, 1941));
        assert_eq!(branch.element_type().unwrap(), "BRAN");
        assert_eq!(
            probe_ref(&branch, "LSTU"),
            None,
            "BRAN 的模板里没有 LSTU，形态 A 那条路在它身上走不通"
        );
        assert_eq!(
            branch.get_ref("HSTU").unwrap(),
            Some(RefNo::new(15_192, 229_429)),
            "外径挂在 HSTU = 15192/229429 上"
        );

        let env = DbElementParamEnv::new(Some(design), None);
        assert_eq!(
            tube_diameter(&env),
            Some(323.85),
            "HSTU → SPCO /A3B/PA300 → CATR → SCOM /AAPA1A0WW 的 PARA[2] = DN300 外径"
        );
        let trace = tube_of(&env);
        assert_eq!(trace.source, COMPONENT_REFERENCE, "设计件自己没有 LSTU");
        assert_eq!(trace.via, "HSTU", "形态 B 在目标的 HSTU 上接住");
        assert_eq!(trace.component, RefNo::new(15_192, 228_639));
        assert_eq!(trace.value, 323.85);
        assert_eq!(
            env.attribute_number(&AttribRef::named(PIPE_OUTSIDE_DIAMETER)),
            Some(323.85),
            "`ATTRIB POD` 也走这条链"
        );
    }

    /// 有 `LSTU` 的设计件照旧走 `LSTU`——接 `COMPRE` 不能把原来那条路改坏。
    ///
    /// `aps250179` 的 `FTUB 2013286723/792`：`LSTU = 15213/258024`
    /// （`SPCO /VANTRUNK-SW5-SS/TUBI/150`）→ `CATR` → `SCOM /TUBI/150`，
    /// `PARA = [150, 35, 726491, 100]`，`PARA[2] = 35`。
    ///
    /// 这只 `PARA` 里那个 `726491` 是没解完的 refno 编码：它这一格落在第 3 格，
    /// 换一只目录件就可能落到第 2 格（`POD` 读的那格）。上界就是为它加的。
    #[test]
    fn a_design_with_lstu_still_uses_lstu() {
        let Some(set) = probe_set(&[("aps250179_0001", "DESI")]) else {
            return;
        };
        let design = set.element(RefNo::new(2_013_286_723, 792));
        assert_eq!(design.element_type().unwrap(), "FTUB");
        assert_eq!(
            design.get_ref("LSTU").unwrap(),
            Some(RefNo::new(15_213, 258_024))
        );
        let env = DbElementParamEnv::new(Some(design), None);
        assert_eq!(tube_diameter(&env), Some(35.0));
        let trace = tube_of(&env);
        assert_eq!(trace.source, "LSTU");
        assert_eq!(trace.via, "LSTU", "设计件自己就有 LSTU 时不走 COMPRE");
        assert_eq!(trace.component, RefNo::new(15_213, 214_166));
        assert_eq!(trace.value, 35.0);
        assert_eq!(
            env.attribute_number(&AttribRef::named(PIPE_OUTSIDE_DIAMETER)),
            Some(35.0)
        );
    }

    /// 目录件的 `PARA[2]` 是垃圾值时，管的外径算没取到（断点里留着原始值）。
    ///
    /// 用的是上面那只 `FTUB` 的目录件 `SCOM /TUBI/150` 本身——它的
    /// `PARA = [150, 35, 726491, 100]`，把 `PARA` 挪一位就是垃圾落在第 2 格的形态。
    /// 这里不去改库，直接把「目录件 + 垃圾 PARA」这条判定用
    /// [`plausible_pipe_outside_diameter`] 钉住；`tube_outside_diameter` 只是它的调用点。
    #[test]
    fn a_junk_para_slot_is_not_an_outside_diameter() {
        // 这只目录件真实存着的四个数：只有前两个与最后一个像尺寸。
        let para = [150.0, 35.0, 726_491.0, 100.0];
        assert_eq!(para.get(1).copied(), Some(35.0), "槽位仍是第 2 格");
        assert!(plausible_pipe_outside_diameter(para[1]));
        assert!(
            !plausible_pipe_outside_diameter(para[2]),
            "726491 不该被当成外径"
        );
        // 换一只目录件、垃圾落到第 2 格时，`POD` 就是答不上来，而不是 726491。
        let junk_slot = [150.0, 726_491.0, 150.0, 150.0];
        assert_eq!(junk_slot.get(1).copied(), Some(726_491.0));
        assert_eq!(
            junk_slot
                .get(1)
                .copied()
                .filter(|value| plausible_pipe_outside_diameter(*value)),
            None
        );
    }

    // ---- `POD`：管没取到时拿什么顶、断在哪一步（真库）----------------------

    /// 支撑件夹在电缆桥架托盘上：托盘既没有 `LSTU` 也没有 `HSTU`，管取不到，`POD` 是离开 P 点的口径。
    ///
    /// `aps250104` 的 `ANCI 2013286648/629`（规格 `RACK-REST-150mm`）与 `2013286648/732`
    /// （`RACK-REST-600mm`），`COMPRE` 指着 `aps250182` 的托盘。E3D 里这两种件 `Q PROP PLOD` 是
    /// 150 / 600，`Q LBOR` 也是 150 / 600；点集里离开点（`LEAV = 2`）的口径写的是 `PARAM 1`。
    #[test]
    fn a_support_on_a_cable_tray_takes_its_leave_bore() {
        let Some(set) = probe_set(&[("aps250104_0001", "DESI")]) else {
            return;
        };
        for (design, bore) in [
            (RefNo::new(2_013_286_648, 629), 150.0),
            (RefNo::new(2_013_286_648, 732), 600.0),
        ] {
            let design = set.element(design);
            assert_eq!(design.element_type().unwrap(), "ANCI");
            let target = design
                .get_element(COMPONENT_REFERENCE)
                .unwrap()
                .expect("COMPRE 指着托盘");
            let tray = target.refno();
            assert_eq!(tray.dbno(), 250_182);
            assert_eq!(target.element_type().unwrap(), "CTRAY");
            assert_eq!(probe_ref(&target, "LSTU"), None);
            assert_eq!(probe_ref(&target, "HSTU"), None);

            let catalogue = catalogue_of(&design);
            let env = DbElementParamEnv::new(Some(design), Some(catalogue));
            assert_eq!(tube_diameter(&env), None, "管取不到");
            let expected = PipeOutsideDiameterMiss {
                broke_at: PipeOutsideDiameterBreak::TargetHasNoTube {
                    target: tray,
                    noun: "CTRAY".to_string(),
                },
                stand_in: PipeOutsideDiameterStandIn::LeaveBore { point: 2 },
                value: bore,
            };
            assert_eq!(
                env.pipe_outside_diameter_diagnostic(),
                Some(PipeOutsideDiameterAnswer::Missed(expected.clone()))
            );
            assert_eq!(
                env.pipe_outside_diameter_miss(),
                None,
                "诊断口不记账：表达式没问过就没有这一笔"
            );
            assert_eq!(
                env.attribute_number(&AttribRef::named(PIPE_OUTSIDE_DIAMETER)),
                Some(bore),
                "`ATTRIB POD` 答离开 P 点的口径，不是 0"
            );
            assert_eq!(env.pipe_outside_diameter_miss(), Some(expected));
        }
    }

    /// 支撑件的 `COMPRE` 去不了：`POD` 也是离开 P 点的口径，断点另记。
    ///
    /// 还是 `/PS-01-00194.1`（规格 `AN02-300mm`），这回只开支撑库和目录库、不开被支撑的支管所在的
    /// `aps250132`——`COMPRE` 指着的元素读不到，与它被删掉之后是同一支（`PPOD` 里 `DGOTO` 失败）。
    /// E3D 在 `COMPRE` 悬空 / 清空的状态下把这只件的下沿摆在 −250，即按 300 算；300 是目录件
    /// `/AN02-12.300` 的 `PARA[1]`，离开点的口径写的就是 `PARAM 1`。管取得到时是 323.85。
    #[test]
    fn a_support_whose_target_cannot_be_reached_takes_its_leave_bore() {
        let Some(set) = probe_set_with(&[("aps250104_0001", "DESI")], Box::new(CatalogueResolver))
        else {
            return;
        };
        let design = set.element(RefNo::new(2_013_286_648, 1016));
        let target = RefNo::new(2_013_286_676, 1941);
        assert_eq!(design.get_ref(COMPONENT_REFERENCE).unwrap(), Some(target));
        let catalogue = catalogue_of(&design);
        assert_eq!(
            real_array(&catalogue, CATALOGUE_PARAM_ARRAY).unwrap()[..2],
            [300.0, 324.0]
        );

        let env = DbElementParamEnv::new(Some(design), Some(catalogue));
        assert_eq!(
            env.attribute_number(&AttribRef::named(PIPE_OUTSIDE_DIAMETER)),
            Some(300.0)
        );
        assert_eq!(
            env.pipe_outside_diameter_miss(),
            Some(PipeOutsideDiameterMiss {
                broke_at: PipeOutsideDiameterBreak::ReferenceOutOfSession { target },
                stand_in: PipeOutsideDiameterStandIn::LeaveBore { point: 2 },
                value: 300.0,
            })
        );
    }

    /// 管件自己的 `LSTU` 走不到目录件、又没有 `COMPRE`：`POD` 是 0，断点记的是 `LSTU` 那条链，
    /// 不和「什么引用都没有」混在一起。
    ///
    /// 上面那只 `FTUB`，这回不开目录库——与 AMS 的 `ATTA 23705/289`（`LSTU` 落到的目录件只在
    /// 没打开的 acp7000 里，E3D 按 `PLOD = 0` 摆支架）是同一种断法。
    #[test]
    fn a_pipe_component_whose_tube_is_out_of_session_answers_zero() {
        let Some(set) = probe_set_with(&[("aps250179_0001", "DESI")], Box::new(NoResolver)) else {
            return;
        };
        let design = set.element(RefNo::new(2_013_286_723, 792));
        assert_eq!(design.element_type().unwrap(), "FTUB");
        let refno = design.refno();
        let env = DbElementParamEnv::new(Some(design), None);
        assert_eq!(
            env.attribute_number(&AttribRef::named(PIPE_OUTSIDE_DIAMETER)),
            Some(0.0)
        );
        assert_eq!(
            env.pipe_outside_diameter_miss(),
            Some(PipeOutsideDiameterMiss {
                broke_at: PipeOutsideDiameterBreak::ChainBroken {
                    holder: refno,
                    attribute: "LSTU",
                    spec: RefNo::new(15_213, 258_024),
                },
                stand_in: PipeOutsideDiameterStandIn::Zero,
                value: 0.0,
            })
        );
    }

    /// 管取到了就没有那一笔。
    #[test]
    fn a_resolved_outside_diameter_leaves_no_miss() {
        let Some(set) = probe_set(&[("aps250104_0001", "DESI")]) else {
            return;
        };
        let design = set.element(RefNo::new(2_013_286_648, 1016));
        let catalogue = catalogue_of(&design);
        let env = DbElementParamEnv::new(Some(design), Some(catalogue));
        assert_eq!(
            env.attribute_number(&AttribRef::named(PIPE_OUTSIDE_DIAMETER)),
            Some(323.85)
        );
        assert_eq!(env.pipe_outside_diameter_miss(), None);
    }

    /// 支撑件自己的目录件，取成可以交给 [`DbElementParamEnv::new`] 的句柄。
    fn catalogue_of(design: &DbElement) -> DbElement {
        let component = component_of(design).expect("支撑件自己的目录件");
        design.db_set().element(component.refno())
    }

    /// 诊断口里「管取到了」的那一支。
    fn tube_of(env: &DesignHostParamEnv<'_>) -> PipeOutsideDiameterTrace {
        match env.pipe_outside_diameter_diagnostic() {
            Some(PipeOutsideDiameterAnswer::Tube(trace)) => trace,
            other => panic!("管应当取得到，得到 {other:?}"),
        }
    }

    /// 引用属性读成 `Option<RefNo>`，把「模板里没这个属性」与「属性 unset / Nulref」
    /// 都折成 `None`。
    ///
    /// 真库上这两种情形都要处理：`ANCI` 的模板里**没有** `LSTU` 这个名字
    /// （`noun_layout.json` 的 `ANCILLARY` 只声明 `COMPRE`），问它得到
    /// `UnknownAttribute` 而不是 `Ok(None)`。生产路径里 `spec_reference` 用
    /// `.ok()?` 同样把两者折成 `None`，所以这个辅助函数与那条路同口径。
    fn probe_ref(element: &DbElement, name: &str) -> Option<RefNo> {
        element.get_ref(name).ok().flatten()
    }

    /// 把一台安装里的库接进一个池子，给上面几条真库断言用。
    ///
    /// 夹具不在就跳过（与 `tests/common::missing` 同一口径）：报一个 skip，而不是让
    /// 「没装库」与「链走错了」在测试输出里长得一样。
    fn probe_set(wanted: &[(&str, &str)]) -> Option<std::sync::Arc<crate::db_element::DbSet>> {
        probe_set_with(wanted, Box::new(ProbeResolver))
    }

    /// [`probe_set`]，跨库引用怎么补开由调用方定——用来摆出「那本库没打开」的情形。
    fn probe_set_with(
        wanted: &[(&str, &str)],
        resolver: Box<dyn crate::db_element::DbFileResolver>,
    ) -> Option<std::sync::Arc<crate::db_element::DbSet>> {
        const APS: &str = r"D:\AVEVA\Projects\E3D3.1\AvevaPlantSample\aps000";
        const ACP: &str = r"D:\AVEVA\Projects\E3D3.1\AvevaCatalogue\acp000";
        const BIN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/schema/e3d31/binaries/");
        let missing: Vec<&str> = wanted
            .iter()
            .map(|(name, _)| *name)
            .filter(|name| {
                !std::path::Path::new(APS).join(name).is_file()
                    && !std::path::Path::new(ACP).join(name).is_file()
            })
            .collect();
        if !missing.is_empty() {
            eprintln!("skipped: fixtures not installed: {}", missing.join(", "));
            return None;
        }
        let set = std::sync::Arc::new(crate::db_element::DbSet::with_resolver(
            std::sync::Arc::new(e3d_attlib::AttlibData::default()),
            resolver,
        ));
        for (name, db_type) in wanted {
            let design = *db_type == "DESI";
            let dir = if design { APS } else { ACP };
            let template = if design { "desvir.dat" } else { "catvir.dat" };
            set.add_db(crate::db_element::DbFilePin {
                file: std::path::Path::new(dir).join(name),
                template: std::path::Path::new(BIN).join(template),
                db_type: Some((*db_type).to_string()),
                sesno: None,
            })
            .expect("开库");
        }
        Some(set)
    }

    /// 按 `dbno` 在安装目录里找库文件（`aps<n>_0001` / `acp<n>_0001`），给
    /// [`probe_set`] 之外那些跨库引用补开用。
    struct ProbeResolver;

    /// 只补开目录库：设计库之间的引用读不到。
    struct CatalogueResolver;

    /// 什么都不补开。
    struct NoResolver;

    impl crate::db_element::DbFileResolver for CatalogueResolver {
        fn resolve(&self, dbno: u32) -> Option<crate::db_element::DbFilePin> {
            ProbeResolver
                .resolve(dbno)
                .filter(|pin| pin.db_type.as_deref() == Some("CATA"))
        }
    }

    impl crate::db_element::DbFileResolver for NoResolver {
        fn resolve(&self, _dbno: u32) -> Option<crate::db_element::DbFilePin> {
            None
        }
    }

    impl crate::db_element::DbFileResolver for ProbeResolver {
        fn resolve(&self, dbno: u32) -> Option<crate::db_element::DbFilePin> {
            const APS: &str = r"D:\AVEVA\Projects\E3D3.1\AvevaPlantSample\aps000";
            const ACP: &str = r"D:\AVEVA\Projects\E3D3.1\AvevaCatalogue\acp000";
            const BIN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/schema/e3d31/binaries/");
            for (dir, prefix, db_type, template) in [
                (APS, "aps", "DESI", "desvir.dat"),
                (ACP, "acp", "CATA", "catvir.dat"),
            ] {
                let file = std::path::Path::new(dir).join(format!("{prefix}{dbno}_0001"));
                if file.is_file() {
                    return Some(crate::db_element::DbFilePin {
                        file,
                        template: std::path::Path::new(BIN).join(template),
                        db_type: Some(db_type.to_string()),
                        sesno: None,
                    });
                }
            }
            None
        }
    }

    // ---- 设计侧是状态宿主时的 `LOHE` 与 `POD` -------------------------------

    /// 内存里的几只元素，给状态宿主当底。成员按属主反推，次序就是列出来的次序。
    struct Elements(Vec<Element>);

    struct Element {
        refno: RefNo,
        noun: &'static str,
        owner: Option<RefNo>,
        attrs: Vec<(&'static str, DescriptorValue)>,
    }

    impl Elements {
        fn find(&self, refno: RefNo) -> Option<&Element> {
            self.0.iter().find(|element| element.refno == refno)
        }

        /// 设计侧是 `refno` 的状态宿主、没有目录件的环境。
        fn env(&self, refno: RefNo) -> DesignHostParamEnv<'_> {
            let host = crate::spatial::branch::design_host::StateDesignHost::new(
                self, refno, None, None,
            );
            DesignHostParamEnv::with_design_host(Some(Box::new(host)), None)
        }
    }

    impl crate::spatial::SpatialState for Elements {
        fn noun(&self, refno: RefNo) -> Option<u32> {
            self.find(refno)
                .map(|element| e3d_attlib::db1_hash(element.noun))
        }

        fn owner(&self, refno: RefNo) -> Option<RefNo> {
            self.find(refno)?.owner
        }

        fn attr(
            &self,
            refno: RefNo,
            hash: u32,
        ) -> Result<Option<DescriptorValue>, crate::spatial::UndecodableAttr> {
            Ok(self.find(refno).and_then(|element| {
                element
                    .attrs
                    .iter()
                    .find(|(name, _)| e3d_attlib::db1_hash(name) == hash)
                    .map(|(_, value)| value.clone())
            }))
        }

        fn members(&self, refno: RefNo) -> Option<Vec<RefNo>> {
            Some(
                self.0
                    .iter()
                    .filter(|element| element.owner == Some(refno))
                    .map(|element| element.refno)
                    .collect(),
            )
        }
    }

    /// `ATTRIB LOHE` 经状态宿主：从开孔件起爬到硬类型是面板的属主，读它名下第一只环的 `HEIG`。
    #[test]
    fn lohe_reads_the_panel_loop_through_a_state_host() {
        let floor = RefNo::new(24_384, 10);
        let other_member = RefNo::new(24_384, 11);
        let ring = RefNo::new(24_384, 12);
        let fitting = RefNo::new(24_384, 13);
        let stray = RefNo::new(24_384, 14);
        let state = Elements(vec![
            Element {
                refno: floor,
                noun: "FLOOR",
                owner: None,
                attrs: vec![],
            },
            Element {
                refno: other_member,
                noun: "PAVE",
                owner: Some(floor),
                attrs: vec![("HEIG", DescriptorValue::Real(7.0))],
            },
            Element {
                refno: ring,
                noun: PANEL_LOOP,
                owner: Some(floor),
                attrs: vec![("HEIG", DescriptorValue::Real(20.0))],
            },
            Element {
                refno: fitting,
                noun: "PFIT",
                owner: Some(floor),
                attrs: vec![],
            },
            Element {
                refno: stray,
                noun: "PFIT",
                owner: None,
                attrs: vec![],
            },
        ]);
        let lohe = AttribRef::named(PANEL_LOOP_HEIGHT);

        assert_eq!(state.env(fitting).attribute_number(&lohe), Some(20.0));
        // `CLIMB` 先比当前元素：面板自己问，答的也是它名下那只环。
        assert_eq!(state.env(floor).attribute_number(&lohe), Some(20.0));
        // 不在面板名下的件答不上，不是 0。
        assert_eq!(state.env(stray).attribute_number(&lohe), None);
    }

    /// `ATTRIB POD` 经状态宿主，管的目录件就在状态里：`LSTU → SPCO → CATR → SCOM` 的 `PARA[2]`。
    #[test]
    fn pod_walks_lstu_to_the_tube_through_a_state_host() {
        let elbow = RefNo::new(24_384, 20);
        let spco = RefNo::new(24_384, 21);
        let scom = RefNo::new(24_384, 22);
        let state = Elements(vec![
            Element {
                refno: elbow,
                noun: "ELBO",
                owner: None,
                attrs: vec![("LSTU", DescriptorValue::RefNo(spco))],
            },
            Element {
                refno: spco,
                noun: "SPCO",
                owner: None,
                attrs: vec![("CATR", DescriptorValue::RefNo(scom))],
            },
            Element {
                refno: scom,
                noun: "SCOM",
                owner: None,
                attrs: vec![(
                    "PARA",
                    DescriptorValue::RealArray(vec![100.0, 114.3, 533_486.0]),
                )],
            },
        ]);
        let env = state.env(elbow);

        assert_eq!(
            env.attribute_number(&AttribRef::named(PIPE_OUTSIDE_DIAMETER)),
            Some(114.3)
        );
        assert_eq!(env.pipe_outside_diameter_miss(), None);
        let trace = tube_of(&env);
        assert_eq!(
            (trace.source, trace.via, trace.component, trace.value),
            ("LSTU", "LSTU", scom, 114.3)
        );
    }

    /// 状态只读一本库。管的链出了这本库，状态宿主换不到那只元素身上，断点与 `DbSet` 开不出
    /// 那本库时是同一种；同一本库里没有的目标是悬空。哪一种都留下那一笔，`POD` 答的 0 不会和
    /// 「取到了」长得一样。
    #[test]
    fn pod_through_a_state_host_says_where_the_chain_left_the_state() {
        let pipe_part = RefNo::new(24_384, 30);
        let support_far = RefNo::new(24_384, 31);
        let support_gone = RefNo::new(24_384, 32);
        let support_on_tray = RefNo::new(24_384, 33);
        let tray = RefNo::new(24_384, 34);
        let gone = RefNo::new(24_384, 99);
        let spec_elsewhere = RefNo::new(20_734, 5);
        let target_elsewhere = RefNo::new(20_734, 6);
        assert_eq!(pipe_part.dbno(), gone.dbno());
        assert_ne!(pipe_part.dbno(), spec_elsewhere.dbno());

        let support = |refno, target| Element {
            refno,
            noun: SUPPORT_ANCILLARY,
            owner: None,
            attrs: vec![(COMPONENT_REFERENCE, DescriptorValue::RefNo(target))],
        };
        let state = Elements(vec![
            Element {
                refno: pipe_part,
                noun: "ATTA",
                owner: None,
                attrs: vec![("LSTU", DescriptorValue::RefNo(spec_elsewhere))],
            },
            support(support_far, target_elsewhere),
            support(support_gone, gone),
            support(support_on_tray, tray),
            Element {
                refno: tray,
                noun: "CTRAY",
                owner: None,
                attrs: vec![],
            },
        ]);
        let broke_at = |design| {
            let env = state.env(design);
            assert_eq!(
                env.attribute_number(&AttribRef::named(PIPE_OUTSIDE_DIAMETER)),
                Some(0.0)
            );
            let miss = env
                .pipe_outside_diameter_miss()
                .expect("管没取到，留下一笔");
            assert_eq!(miss.stand_in, PipeOutsideDiameterStandIn::Zero);
            miss.broke_at
        };

        assert_eq!(
            broke_at(pipe_part),
            PipeOutsideDiameterBreak::ChainBroken {
                holder: pipe_part,
                attribute: "LSTU",
                spec: spec_elsewhere,
            }
        );
        assert_eq!(
            broke_at(support_far),
            PipeOutsideDiameterBreak::ReferenceOutOfSession {
                target: target_elsewhere
            }
        );
        assert_eq!(
            broke_at(support_gone),
            PipeOutsideDiameterBreak::ReferenceDangling { target: gone }
        );
        assert_eq!(
            broke_at(support_on_tray),
            PipeOutsideDiameterBreak::TargetHasNoTube {
                target: tray,
                noun: "CTRAY".to_string(),
            }
        );
    }

    // ---- 保温选件链上读不出的成员 ---------------------------------------------

    /// 每个答案都写死的设计侧宿主，只为摆出「成员在成员表里、记录却读不出」：真库上摆不出这样的成员，
    /// 状态宿主遇到它又是直接换不过去。`noun` 是 `None` 的元素就是读不出的那一只。
    struct Canned<'w> {
        world: &'w [CannedElement],
        refno: RefNo,
    }

    struct CannedElement {
        refno: RefNo,
        noun: Option<&'static str>,
        attrs: Vec<(&'static str, DescriptorValue)>,
        members: Vec<RefNo>,
    }

    impl Canned<'_> {
        fn readable(&self) -> Result<&CannedElement, DbElementError> {
            self.world
                .iter()
                .find(|element| element.refno == self.refno && element.noun.is_some())
                .ok_or_else(|| DbElementError::Parse {
                    refno: self.refno,
                    detail: "夹具里这只元素读不出".to_string(),
                })
        }
    }

    impl<'d, 'w: 'd> DesignHost<'d> for Canned<'w> {
        fn refno(&self) -> RefNo {
            self.refno
        }

        fn noun_name(&self) -> Option<String> {
            self.readable().ok()?.noun.map(str::to_string)
        }

        fn attribute(&self, name: &str) -> Result<Option<DescriptorValue>, DbElementError> {
            Ok(self
                .readable()?
                .attrs
                .iter()
                .find(|(known, _)| *known == name)
                .map(|(_, value)| value.clone()))
        }

        fn number(
            &self,
            _name: &str,
            _env: &dyn ParamEnv,
        ) -> Result<AttributeNumber, DbElementError> {
            self.readable().map(|_| AttributeNumber::Unset)
        }

        fn attribute_names(&self) -> Result<Vec<String>, DbElementError> {
            Ok(self
                .readable()?
                .attrs
                .iter()
                .map(|(name, _)| name.to_string())
                .collect())
        }

        fn has_attribute(&self, name: &str) -> Result<bool, DbElementError> {
            Ok(self.attribute_names()?.iter().any(|known| known == name))
        }

        fn uda_by_key(&self, _key: u32) -> Result<Option<DescriptorValue>, DbElementError> {
            self.readable().map(|_| None)
        }

        fn reference(&self, name: &str) -> Result<Option<RefNo>, DbElementError> {
            Ok(match self.attribute(name)? {
                Some(DescriptorValue::RefNo(refno)) if refno.is_valid() => Some(refno),
                _ => None,
            })
        }

        fn owner(&self) -> Result<Option<RefNo>, DbElementError> {
            self.readable().map(|_| None)
        }

        fn members(&self) -> Result<Vec<RefNo>, DbElementError> {
            Ok(self.readable()?.members.clone())
        }

        fn host_for(&self, refno: RefNo) -> Option<Box<dyn DesignHost<'d> + 'd>> {
            Some(Box::new(Canned {
                world: self.world,
                refno,
            }))
        }

        fn element_exists(&self, refno: RefNo) -> Result<bool, DbElementError> {
            Ok(self.world.iter().any(|element| element.refno == refno))
        }

        fn uda_catalog(&self) -> Option<&crate::uda_catalog::UdaCatalog> {
            None
        }
    }

    /// 保温规格名下有一只成员的记录读不出：`IPARAM` 答不上，不是零保温。
    ///
    /// [`DbElementParamEnv::iparam`] 的约定是「解析 / 跨库读取错误保留为 `None`，不能把数据库缺失伪装成
    /// 零保温」。选件链逐个成员问 noun：读不出的成员如果被当成「不是 `TEXT` 的成员」留在候选里，
    /// 链就在它身上静静地停下，`IPARAM 1` 答成 0。
    #[test]
    fn an_unreadable_member_on_the_insulation_chain_is_not_zero_insulation() {
        let design = RefNo::new(24_384, 40);
        let spec = RefNo::new(24_384, 41);
        let unreadable = RefNo::new(24_384, 42);
        let world = [
            CannedElement {
                refno: design,
                noun: Some("ELBO"),
                attrs: vec![("ISPE", DescriptorValue::RefNo(spec))],
                members: vec![],
            },
            CannedElement {
                refno: spec,
                noun: Some("SPEC"),
                attrs: vec![],
                members: vec![unreadable],
            },
            CannedElement {
                refno: unreadable,
                noun: None,
                attrs: vec![],
                members: vec![],
            },
        ];
        let env = DesignHostParamEnv::with_design_host(
            Some(Box::new(Canned {
                world: &world,
                refno: design,
            })),
            None,
        );

        assert_eq!(env.iparam(1), None);
    }

    /// 对照：同一条链，规格名下没有可选的成员时是零个保温参数，`IPARAM 1` 是 0——上一条拦的不是这个。
    #[test]
    fn an_insulation_spec_with_no_choice_is_zero_insulation() {
        let design = RefNo::new(24_384, 50);
        let spec = RefNo::new(24_384, 51);
        let world = [
            CannedElement {
                refno: design,
                noun: Some("ELBO"),
                attrs: vec![("ISPE", DescriptorValue::RefNo(spec))],
                members: vec![],
            },
            CannedElement {
                refno: spec,
                noun: Some("SPEC"),
                attrs: vec![],
                members: vec![],
            },
        ];
        let env = DesignHostParamEnv::with_design_host(
            Some(Box::new(Canned {
                world: &world,
                refno: design,
            })),
            None,
        );

        assert_eq!(env.iparam(1), Some(0.0));
    }

    #[test]
    fn direction_angle_rejects_distance_typed_design_param_and_lookup_distinguishes_no_array() {
        let wall = RefNo::new(24_384, 60);
        let fitting = RefNo::new(24_384, 61);
        let state = Elements(vec![
            Element {
                refno: wall,
                noun: "STWALL",
                owner: None,
                attrs: vec![("DESP", DescriptorValue::RealArray(vec![500.0]))],
            },
            Element {
                refno: fitting,
                noun: "FITT",
                owner: Some(wall),
                attrs: vec![
                    ("DESP", DescriptorValue::RealArray(vec![90.0, 45.0])),
                    (
                        "UNIPAR",
                        DescriptorValue::WordArray(vec![DIST_TYPE, NONE_TYPE]),
                    ),
                ],
            },
        ]);
        let env = state.env(fitting);

        // Build `X ( ATTRIB DESP[n] ) Z`: DESP[1] (DIST) fails and DESP[2] (unitless) yields +45° turn.
        let desp = i32::from_ne_bytes(e3d_attlib::db1_hash("DESP").to_ne_bytes()) as u32;
        let ptcd_for = |exp_word: u32| -> [u32; 24] {
            [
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
                exp_word,
                0,
                0,
                106,
                2,
                desp,
                u32::MAX,
                u32::MAX,
                0,
                1601,
                1701,
                15,
                61,
            ]
        };
        let ptcd_desp1 = ptcd_for(1_073_742_847);
        let ptcd_desp2 = ptcd_for(1_073_742_848);
        assert_eq!(crate::record::direction_spec::direction(&ptcd_desp1, &env), None);
        let turned = crate::record::direction_spec::direction(&ptcd_desp2, &env)
            .expect("unitless DESP[2] angle resolves");
        let root_half = 0.5_f64.sqrt();
        assert!((turned[0] - root_half).abs() < 1e-12);
        assert!((turned[2] - root_half).abs() < 1e-12);
        assert_eq!(
            env.lookup_parameter_attribute(&AttribRef::subscripted("ODES", 1.0)),
            ParameterLookup::NoArray
        );
        assert_eq!(
            env.lookup_parameter_attribute(&AttribRef::subscripted("DESP", 9.0)),
            ParameterLookup::OutOfRange
        );
    }

#[test]
fn rpro_and_host_section_evaluate_in_memory_via_design_host() {
    use std::collections::HashMap;

    #[derive(Clone)]
    struct Node {
        noun: &'static str,
        owner: Option<RefNo>,
        members: Vec<RefNo>,
        attrs: HashMap<&'static str, DescriptorValue>,
        refs: HashMap<&'static str, RefNo>,
        full_numbers: HashMap<&'static str, AttributeNumber>,
    }

    struct World {
        nodes: HashMap<RefNo, Node>,
    }

    struct Host<'a> {
        world: &'a World,
        refno: RefNo,
    }

    impl<'d> DesignHost<'d> for Host<'d> {
        fn refno(&self) -> RefNo {
            self.refno
        }
        fn noun_name(&self) -> Option<String> {
            self.world.nodes.get(&self.refno).map(|n| n.noun.to_string())
        }
        fn attribute(&self, name: &str) -> Result<Option<DescriptorValue>, DbElementError> {
            Ok(self
                .world
                .nodes
                .get(&self.refno)
                .and_then(|n| n.attrs.get(name))
                .cloned())
        }
        fn number(&self, name: &str, _env: &dyn ParamEnv) -> Result<AttributeNumber, DbElementError> {
            if let Some(n) = self.world.nodes.get(&self.refno) {
                if let Some(DescriptorValue::Real(v)) = n.attrs.get(name) {
                    return Ok(AttributeNumber::Stored(*v));
                }
            }
            Ok(AttributeNumber::Unset)
        }
        fn number_full(
            &self,
            name: &str,
            _env: &dyn ParamEnv,
        ) -> Result<AttributeNumber, DbElementError> {
            if let Some(n) = self.world.nodes.get(&self.refno) {
                if let Some(ans) = n.full_numbers.get(name) {
                    return Ok(ans.clone());
                }
            }
            Ok(AttributeNumber::Unset)
        }
        fn attribute_names(&self) -> Result<Vec<String>, DbElementError> {
            Ok(Vec::new())
        }
        fn has_attribute(&self, name: &str) -> Result<bool, DbElementError> {
            Ok(self
                .world
                .nodes
                .get(&self.refno)
                .is_some_and(|n| n.attrs.contains_key(name)))
        }
        fn uda_by_key(&self, _key: u32) -> Result<Option<DescriptorValue>, DbElementError> {
            Ok(None)
        }
        fn reference(&self, name: &str) -> Result<Option<RefNo>, DbElementError> {
            Ok(self
                .world
                .nodes
                .get(&self.refno)
                .and_then(|n| n.refs.get(name).copied()))
        }
        fn owner(&self) -> Result<Option<RefNo>, DbElementError> {
            Ok(self.world.nodes.get(&self.refno).and_then(|n| n.owner))
        }
        fn members(&self) -> Result<Vec<RefNo>, DbElementError> {
            Ok(self
                .world
                .nodes
                .get(&self.refno)
                .map(|n| n.members.clone())
                .unwrap_or_default())
        }
        fn host_for(&self, refno: RefNo) -> Option<Box<dyn DesignHost<'d> + 'd>> {
            self.world.nodes.contains_key(&refno).then(|| {
                Box::new(Host {
                    world: self.world,
                    refno,
                }) as Box<dyn DesignHost<'d> + 'd>
            })
        }
        fn element_exists(&self, refno: RefNo) -> Result<bool, DbElementError> {
            Ok(self.world.nodes.contains_key(&refno))
        }
        fn uda_catalog(&self) -> Option<&crate::uda_catalog::UdaCatalog> {
            None
        }
    }

    let design_r = RefNo::new(100, 1);
    let cat_r = RefNo::new(100, 2);
    let ptdtre_r = RefNo::new(100, 3);
    let dtre_r = RefNo::new(100, 4);
    let row_pt_r = RefNo::new(100, 5);
    let row_dtre_r = RefNo::new(100, 6);
    let row_tlen_r = RefNo::new(100, 7);
    let row_fallback_r = RefNo::new(100, 8);
    let host_sec_r = RefNo::new(100, 9);

    let mut nodes = HashMap::new();
    nodes.insert(
        design_r,
        Node {
            noun: "FTUB",
            owner: None,
            members: vec![],
            attrs: HashMap::from([
                ("HEIG", DescriptorValue::Real(1500.0)),
                ("DESP", DescriptorValue::RealArray(vec![25.0])),
            ]),
            refs: HashMap::new(),
            full_numbers: HashMap::new(),
        },
    );
    nodes.insert(
        cat_r,
        Node {
            noun: "SCOM",
            owner: None,
            members: vec![],
            attrs: HashMap::from([("PARA", DescriptorValue::RealArray(vec![100.0]))]),
            refs: HashMap::from([("PTDTRE", ptdtre_r), ("DTRE", dtre_r)]),
            full_numbers: HashMap::new(),
        },
    );
    nodes.insert(
        ptdtre_r,
        Node {
            noun: "DTSE",
            owner: None,
            members: vec![row_pt_r],
            attrs: HashMap::new(),
            refs: HashMap::new(),
            full_numbers: HashMap::new(),
        },
    );
    nodes.insert(
        dtre_r,
        Node {
            noun: "DTSE",
            owner: None,
            members: vec![row_dtre_r, row_tlen_r, row_fallback_r],
            attrs: HashMap::new(),
            refs: HashMap::new(),
            full_numbers: HashMap::new(),
        },
    );
    nodes.insert(
        row_pt_r,
        Node {
            noun: "DATA",
            owner: None,
            members: vec![],
            attrs: HashMap::from([
                ("DKEY", DescriptorValue::Text("RADI".into())),
                ("PURP", DescriptorValue::Text("DATA".into())),
                ("NUMB", DescriptorValue::Int(1)),
            ]),
            refs: HashMap::new(),
            full_numbers: HashMap::from([(
                "PPRO",
                AttributeNumber::Evaluated {
                    value: 111.0,
                    form: ExpressionForm::Pml,
                },
            )]),
        },
    );
    nodes.insert(
        row_dtre_r,
        Node {
            noun: "DATA",
            owner: None,
            members: vec![],
            attrs: HashMap::from([
                ("DKEY", DescriptorValue::Text("RADI".into())),
                ("PURP", DescriptorValue::Text("DESP".into())),
                ("NUMB", DescriptorValue::Int(1)),
            ]),
            refs: HashMap::new(),
            full_numbers: HashMap::new(),
        },
    );
    nodes.insert(
        row_tlen_r,
        Node {
            noun: "DATA",
            owner: None,
            members: vec![],
            attrs: HashMap::from([
                ("DKEY", DescriptorValue::Text("TLEN".into())),
                ("PURP", DescriptorValue::Text("EXPR".into())),
            ]),
            refs: HashMap::new(),
            full_numbers: HashMap::new(),
        },
    );
    nodes.insert(
        row_fallback_r,
        Node {
            noun: "DATA",
            owner: None,
            members: vec![],
            attrs: HashMap::from([("DKEY", DescriptorValue::Text("FALL".into()))]),
            refs: HashMap::new(),
            full_numbers: HashMap::from([
                (
                    "PPRO",
                    AttributeNumber::Unresolved {
                        form: ExpressionForm::Pml,
                        text: Some("bad".into()),
                    },
                ),
                (
                    "DPRO",
                    AttributeNumber::Evaluated {
                        value: 42.0,
                        form: ExpressionForm::Pml,
                    },
                ),
            ]),
        },
    );
    nodes.insert(
        host_sec_r,
        Node {
            noun: "STWALL",
            owner: None,
            members: vec![],
            attrs: HashMap::from([("DESP", DescriptorValue::RealArray(vec![333.0]))]),
            refs: HashMap::new(),
            full_numbers: HashMap::new(),
        },
    );

    let world = World { nodes };
    let env = DesignHostParamEnv::with_hosts(
        Some(Box::new(Host {
            world: &world,
            refno: design_r,
        })),
        Some(Rc::new(Host {
            world: &world,
            refno: cat_r,
        })),
    )
    .with_host_section_host(Rc::new(Host {
        world: &world,
        refno: host_sec_r,
    }));

    assert_eq!(env.rpro("RADI"), Some(111.0), "PTDTRE overrides DTRE");
    assert_eq!(env.rpro("TLEN"), Some(1500.0), "FTUB TLEN falls back to HEIG");
    assert_eq!(env.rpro("FALL"), Some(42.0), "failed PPRO falls back to DPRO");
    assert_eq!(env.parameter(ParamArray::ODes, 1), Some(333.0));

    struct PrevHook;
    impl ParamEnvHook for PrevHook {
        fn attribute_number(
            &self,
            attribute: &AttribRef<'_>,
            _inner: &dyn ParamEnv,
        ) -> Option<Option<f64>> {
            (attribute.owner_chain == ["PREV"] && attribute.name == "HEIG")
                .then_some(Some(999.0))
        }
    }

    let overlaid = ParamEnvOverlay::new(env, PrevHook);
    assert_eq!(overlaid.param(1), Some(100.0));
    assert_eq!(overlaid.attribute_number(&AttribRef::named("HEIG")), Some(1500.0));
    assert_eq!(
        overlaid.attribute_number(&AttribRef {
            name: "HEIG",
            subscript: None,
            qualifier: None,
            owner_chain: &["PREV"],
        }),
        Some(999.0)
    );
}

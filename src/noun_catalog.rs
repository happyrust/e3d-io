//! Optional live-E3D noun/attribute catalog.
//!
//! The catalog complements, but never replaces, the authoritative physical
//! descriptors loaded from `desvir.dat`: `noun_layout.json` supplies the
//! ordered logical attribute surface and `noun_attr_fields.json` preserves all
//! exported `DbAttributeField` values. Physical offsets, sizes and storage
//! layouts continue to come exclusively from [`NounTemplate`].

use std::collections::VecDeque;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use serde_json::{Map, Value};

use crate::fast_hash::FxHashMap;

use crate::record::descriptor::{
    AttributeExtractionStatus, DescriptorValue, ElementExtraction, ExtractedAttribute, StorageShape,
};
use crate::record::template::{NounTemplate, TemplateAttr};
use crate::refno::RefNo;

#[derive(Debug, Clone, PartialEq)]
pub struct CatalogAttribute {
    pub name: String,
    pub hash: u32,
    pub type_code: u32,
    pub type_name: String,
    pub is_array: bool,
    pub max_size: u32,
    pub true_size: u32,
    pub is_uda: bool,
    pub is_pseudo: bool,
    pub hidden: bool,
    pub no_claim: bool,
    pub default_probe: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CatalogNoun {
    pub noun: String,
    pub short_name: String,
    pub noun_hash: u32,
    pub base: String,
    pub hard: String,
    pub is_udet: bool,
    pub is_pseudo: bool,
    pub is_world: bool,
    pub is_primary: bool,
    pub visible: bool,
    pub db_types: Vec<u32>,
    /// Preserved in exactly the order emitted by live E3D.
    pub attrs: Vec<CatalogAttribute>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AttributeFieldRecord {
    pub name: String,
    /// Every exported `DbAttributeField` value, retained without narrowing the
    /// live schema. Callers can interpret individual fields such as `DCHC`.
    pub fields: Map<String, Value>,
}

/// 一个存储号在某个 noun 上真正对应的属性——见 [`NounCatalog::apply_attlib_storage_aliases`]。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageAlias {
    /// E3D 在这个 noun 上认的短名（`DETR`）。
    pub name: String,
    /// 那个属性自己的名字 hash（`db1_hash("DETR")`），不是存储号。
    pub attribute_hash: u32,
    /// `q att` 印的抬头（`Detref`）。
    pub heading: String,
}

/// 已知的「存储号沿用」：`(存成谁的号, 实际是哪个属性)`，都按 DB 短名写。
///
/// `DETR`（Detref，目录 noun 上指向 SDTE 的引用）在 `*vir.dat` 里占的是 `DETA`
/// （Detail，设计 noun 上的布尔标志）的存储号 565843——两者在 attlib 里是两条独立记录、
/// 两个名字 hash，只是 DETR 的槽位号沿用了老名字。哪些 noun 上 565843 是 DETR，不写死
/// 在这里：由 attlib 的目录值列（[`e3d_attlib::parser::CatalogueValueList`]）按 noun
/// 点名，这里只列「哪两个名字共用一个号」。
const SHARED_STORAGE_IDS: [(&str, &str); 1] = [("DETA", "DETR")];

#[derive(Debug, Clone, Default)]
pub struct NounCatalog {
    nouns: Vec<CatalogNoun>,
    noun_indices: FxHashMap<u32, usize>,
    fields: FxHashMap<u32, AttributeFieldRecord>,
    /// `(noun hash, 存储号)` → 这一格在这个 noun 上的真名。
    storage_aliases: FxHashMap<(u32, u32), StorageAlias>,
    /// 别名属性自己的名字 hash → 抬头，补 [`Self::query_heading`] 在导出里查不到的那几个。
    alias_headings: FxHashMap<u32, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReconciledSource {
    CatalogAndDescriptor,
    CatalogOnly,
    DescriptorOnly,
}

#[derive(Debug)]
pub struct ReconciledAttribute<'a> {
    pub source: ReconciledSource,
    pub catalog_ordinal: Option<usize>,
    pub descriptor_ordinal: Option<usize>,
    pub catalog: Option<&'a CatalogAttribute>,
    pub descriptor: Option<&'a TemplateAttr>,
    pub fields: Option<&'a AttributeFieldRecord>,
}

#[derive(Debug)]
pub struct ReconciledNoun<'a> {
    pub noun: Option<&'a CatalogNoun>,
    pub attributes: Vec<ReconciledAttribute<'a>>,
}

impl NounCatalog {
    pub fn parse(layout_json: &str, fields_json: &str) -> Result<Self, CatalogError> {
        let layout: Value = serde_json::from_str(layout_json)?;
        let (nouns, noun_indices) = parse_layout_owned(layout)?;
        let fields: Value = serde_json::from_str(fields_json)?;
        let parsed_fields = parse_fields_owned(fields)?;
        Self::finish_build(nouns, noun_indices, parsed_fields)
    }

    fn finish_build(
        nouns: Vec<CatalogNoun>,
        noun_indices: FxHashMap<u32, usize>,
        parsed_fields: FxHashMap<u32, AttributeFieldRecord>,
    ) -> Result<Self, CatalogError> {
        for noun in &nouns {
            for attr in &noun.attrs {
                if !parsed_fields.contains_key(&attr.hash) {
                    return Err(CatalogError::MissingAttributeFields {
                        noun: noun.noun.clone(),
                        attribute: attr.name.clone(),
                        hash: attr.hash,
                    });
                }
            }
        }

        Ok(Self {
            nouns,
            noun_indices,
            fields: parsed_fields,
            storage_aliases: FxHashMap::default(),
            alias_headings: FxHashMap::default(),
        })
    }

    /// 按 attlib 给共用存储号的那几格起对名字（[`SHARED_STORAGE_IDS`]）。
    ///
    /// 活 E3D 导出的目录只按 hash 记名字：`.NET DbAttribute` 把 SPCO 上 565843 那一格
    /// 解成了 `DETA`，`noun_attr_fields.json` 里连 `DETR` 这条记录都没有，所以面板在
    /// SPCO / GPART / PRTELE 上印 `DETA`，E3D 那一页印的却是 `Detref`（2026-09-19
    /// 活 E3D：这三个 noun 上 `Q DETA` 报 `does not have attribute DETA`，`Q DETR`
    /// 答 `Detref …`；BRAN 上 `Q DETA` 答 `Detail false`、`Q DETR` 报错）。
    ///
    /// 规则：对 [`SHARED_STORAGE_IDS`] 里的每一对 `(存成谁的号, 实际属性)`，一个 noun
    /// 的布局声明了那个存储号、**且** attlib 的目录值列在这个 noun 名下点了实际属性，
    /// 这一格就按实际属性起名；抬头取 attlib 元数据记录里的 `Detref`，取不到退回短名。
    /// 两个条件缺一不算：只看布局会把 BRAN 的 Detail 也改掉，只看 attlib 会给没有这一
    /// 格的 noun 凭空起名。返回起了名的格数。
    pub fn apply_attlib_storage_aliases(
        &mut self,
        attlib: &e3d_attlib::AttlibData,
        metadata: &crate::attlib_metadata::AttributeMetadataCatalog,
    ) -> usize {
        let mut applied = 0;
        for (stored_as, attribute) in SHARED_STORAGE_IDS {
            let stored_hash = e3d_attlib::db1_hash(stored_as);
            let attribute_hash = e3d_attlib::db1_hash(attribute);
            let listed: Vec<&str> = attlib.catalogue_value_nouns(attribute_hash).collect();
            if listed.is_empty() {
                continue;
            }
            let heading = metadata
                .report_name(attribute_hash)
                .map_or_else(|| attribute.to_owned(), str::to_owned);
            for noun in &self.nouns {
                let declares_slot = noun.attrs.iter().any(|attr| attr.hash == stored_hash);
                let named_by_attlib = listed
                    .iter()
                    .any(|written| noun_name_matches(noun, written));
                if !(declares_slot && named_by_attlib) {
                    continue;
                }
                self.storage_aliases.insert(
                    (noun.noun_hash, stored_hash),
                    StorageAlias {
                        name: attribute.to_owned(),
                        attribute_hash,
                        heading: heading.clone(),
                    },
                );
                applied += 1;
            }
            if applied > 0 {
                self.alias_headings.insert(attribute_hash, heading);
            }
        }
        applied
    }

    /// 这个 noun 上这一存储号的真名，没有别名就是 `None`（照存储号自己的名字印）。
    pub fn storage_alias(&self, noun_hash: u32, stored_hash: u32) -> Option<&StorageAlias> {
        self.storage_aliases.get(&(noun_hash, stored_hash))
    }

    /// 把抽取件里共用存储号的那几格改成这个 noun 上的真名（值与 hash 不动：值本来
    /// 就按模板的两字 REF 读对了，hash 仍是槽位号，类型默认值那几步靠它配对）。
    /// 返回改了名的格数。
    pub fn apply_storage_aliases(&self, extraction: &mut ElementExtraction) -> usize {
        if self.storage_aliases.is_empty() {
            return 0;
        }
        let mut renamed = 0;
        for extracted in &mut extraction.attributes {
            let Some(alias) = self.storage_alias(extraction.noun_hash, extracted.hash) else {
                continue;
            };
            if extracted.name != alias.name {
                extracted.name = alias.name.clone();
                renamed += 1;
            }
        }
        if renamed > 0 {
            extraction.invalidate_attr_index();
        }
        renamed
    }

    pub fn read(
        layout_path: impl AsRef<Path>,
        fields_path: impl AsRef<Path>,
    ) -> Result<Self, CatalogError> {
        let layout_path = layout_path.as_ref();
        let fields_path = fields_path.as_ref();
        let layout_file = File::open(layout_path).map_err(|source| CatalogError::Read {
            path: layout_path.display().to_string(),
            source,
        })?;
        let layout: Value = serde_json::from_reader(BufReader::new(layout_file))?;
        let (nouns, noun_indices) = parse_layout_owned(layout)?;

        let fields_file = File::open(fields_path).map_err(|source| CatalogError::Read {
            path: fields_path.display().to_string(),
            source,
        })?;
        let fields: Value = serde_json::from_reader(BufReader::new(fields_file))?;
        let parsed_fields = parse_fields_owned(fields)?;

        Self::finish_build(nouns, noun_indices, parsed_fields)
    }

    pub fn noun_count(&self) -> usize {
        self.nouns.len()
    }

    pub fn field_count(&self) -> usize {
        self.fields.len()
    }

    pub fn declaration_count(&self) -> usize {
        self.nouns.iter().map(|noun| noun.attrs.len()).sum()
    }

    pub fn attribute_field_value_count(&self) -> usize {
        self.fields.values().map(|record| record.fields.len()).sum()
    }

    pub fn noun(&self, noun_hash: u32) -> Option<&CatalogNoun> {
        self.noun_indices
            .get(&noun_hash)
            .and_then(|index| self.nouns.get(*index))
    }

    pub fn attribute_fields(&self, hash: u32) -> Option<&AttributeFieldRecord> {
        self.fields.get(&hash)
    }

    /// The heading `q att` prints for one attribute.
    ///
    /// [`AttributeMetadataCatalog`] recovers a name by walking the `attlib.dat`
    /// metadata record and taking the first token without whitespace, which is
    /// the heading for most attributes but not all: `BANG` yields
    /// `BangleDoubleConverter` and `POS` yields `PositonEditor`, both editor
    /// labels rather than headings. `QTXT` is the exported query text itself,
    /// so it needs no recovery — it says `Bangle`, which is what E3D printed.
    ///
    /// No two of the 4271 exported attributes share a `QTXT`, so a heading
    /// found here identifies one attribute.
    ///
    /// [`AttributeMetadataCatalog`]: crate::attlib_metadata::AttributeMetadataCatalog
    pub fn query_heading(&self, hash: u32) -> Option<&str> {
        let exported = self
            .fields
            .get(&hash)
            .and_then(|record| record.fields.get("QTXT")?.get("s")?.as_str());
        // 导出里没有的只有共用存储号的别名属性（`DETR`）：那条记录活 E3D 的 .NET
        // 导出按 hash 去重时丢了，抬头从 attlib 元数据来。
        exported.or_else(|| self.alias_headings.get(&hash).map(String::as_str))
    }

    /// Materialise defaults for descriptor rows that have no persisted
    /// implicit or explicit value.
    ///
    /// IDA's `DB_Element::atdefault` first tries the persisted attribute and
    /// then resolves a type-specific default. Array absence remains `unset`;
    /// scalar BOOL/DOUBLE/ELEMENT values materialise as false/zero/Nulref;
    /// strings, words, directions and datetimes remain the distinct E3D
    /// `unset` value. Pseudo attributes are deliberately left unresolved for
    /// the derived-attribute evaluator.
    ///
    /// The default is the type's and not the attribute's: what the catalog
    /// records as a given attribute's own default — `QTYPE ANY`, `CLUTCH
    /// AUTO`, `WELDTY MANU` — is not what `q att` prints for an element that
    /// stores nothing. All six such rows in the 128-element TTY sample print
    /// `unset`, and no row in it is answered by a non-zero declared default.
    /// Enrich an extracted element in the single order E3D's descriptor
    /// pipeline expects: storage aliases -> static type-zero defaults ->
    /// local runtime-derived rules -> pseudo type-zero defaults.
    pub fn enrich_extraction(&self, extraction: &mut ElementExtraction) -> usize {
        self.apply_storage_aliases(extraction)
            + self.apply_static_defaults(extraction)
            + self.apply_runtime_derived(extraction)
            + self.apply_pseudo_defaults(extraction)
    }

    /// Type-zero defaults for stored attributes that the descriptor leaves
    /// `NonImplicit`.
    pub fn apply_static_defaults(&self, extraction: &mut ElementExtraction) -> usize {
        self.apply_defaults_filtered(extraction, false)
    }

    /// Type-zero fallback defaults for pseudo attributes left `NonImplicit`
    /// after [`Self::apply_runtime_derived`].
    pub fn apply_pseudo_defaults(&self, extraction: &mut ElementExtraction) -> usize {
        self.apply_defaults_filtered(extraction, true)
    }

    fn apply_defaults_filtered(&self, extraction: &mut ElementExtraction, pseudo: bool) -> usize {
        let Some(noun) = self.noun(extraction.noun_hash) else {
            return 0;
        };
        let mut catalog_by_hash: FxHashMap<u32, VecDeque<&CatalogAttribute>> = FxHashMap::default();
        for attribute in &noun.attrs {
            catalog_by_hash
                .entry(attribute.hash)
                .or_default()
                .push_back(attribute);
        }

        let mut resolved = 0;
        for extracted in &mut extraction.attributes {
            let Some(catalog) = catalog_by_hash
                .get_mut(&extracted.hash)
                .and_then(VecDeque::pop_front)
            else {
                continue;
            };
            if extracted.status != AttributeExtractionStatus::NonImplicit
                || catalog.is_pseudo != pseudo
            {
                continue;
            }
            let Some(value) = type_zero(catalog, extracted.storage_type_code) else {
                continue;
            };
            extracted.value = Some(value);
            extracted.status = AttributeExtractionStatus::CatalogDefault;
            resolved += 1;
        }
        resolved
    }

    /// Evaluate pseudo attributes whose E3D runtime rule is known locally.
    ///
    /// IDA shows that `DB_Element::getAtt(double&)` initializes the result to
    /// zero before dispatching a pseudo getter. The BRAN head/tail duct
    /// dimensions are pseudo attributes. For a circular end, identified by a
    /// positive persisted bore, the duct width and height therefore resolve to
    /// zero. A zero or absent bore is deliberately left unresolved because it
    /// may denote a rectangular duct whose dimensions require the Design
    /// plugger.
    ///
    /// Core3D's Design text plugger (`DESPTX`) dispatches `INCO` to `QROFCN`
    /// and `RLSTOR` to `QROSRU`. When their backing integer arrays are absent,
    /// `QROFCN` reports no text while `QROSRU` emits the literal `unset`. An
    /// explicit backing value has already changed the extraction status before
    /// this evaluator runs, so these defaults only claim genuinely absent data.
    pub fn apply_runtime_derived(&self, extraction: &mut ElementExtraction) -> usize {
        let Some(noun) = self.noun(extraction.noun_hash) else {
            return 0;
        };
        if noun.short_name == "UDA" {
            let default_unit = text_value(extraction, "UUNI");
            let uda_name = text_value(extraction, "NAME").and_then(|name| {
                name.rsplit('/')
                    .find(|part| !part.is_empty())
                    .map(str::to_owned)
            });
            let mut resolved = 0;
            if let Some(default_unit) = default_unit {
                for extracted in &mut extraction.attributes {
                    if extracted.name == "TUNI"
                        && matches!(
                            extracted.status,
                            AttributeExtractionStatus::NonImplicit
                                | AttributeExtractionStatus::CatalogDefault
                        )
                    {
                        extracted.value = Some(DescriptorValue::Text(default_unit.clone()));
                        extracted.status = AttributeExtractionStatus::RuntimeDerived {
                            evaluator: "uda_default_unit_falls_back_to_dimension".into(),
                        };
                        resolved += 1;
                    }
                }
            }
            if !extraction
                .attributes
                .iter()
                .any(|attribute| attribute.name == "UDNA")
            {
                if let (Some(value), Some(catalog)) = (
                    uda_name,
                    noun.attrs.iter().find(|attribute| attribute.name == "UDNA"),
                ) {
                    let descriptor = TemplateAttr::single_word(catalog.hash);
                    extraction.attributes.push(ExtractedAttribute {
                        hash: catalog.hash,
                        name: catalog.name.clone(),
                        storage_type_code: descriptor.storage_type_code,
                        semantic_type_code: Some(catalog.type_code),
                        semantic_size: Some(catalog.max_size),
                        semantics: None,
                        layout: extraction.layout,
                        storage: descriptor.storage(extraction.layout),
                        status: AttributeExtractionStatus::RuntimeDerived {
                            evaluator: "uda_name_from_element_name".into(),
                        },
                        value: Some(DescriptorValue::Text(value)),
                    });
                    resolved += 1;
                }
            }
            return resolved;
        }
        if noun.short_name != "BRAN" {
            return 0;
        }

        let circular_head = positive_real(extraction, "HBOR");
        let circular_tail = positive_real(extraction, "TBOR");
        let mut resolved = 0;
        for extracted in &mut extraction.attributes {
            if extracted.status != AttributeExtractionStatus::NonImplicit {
                continue;
            }
            let circular_end = match extracted.name.as_str() {
                "HEADW" | "HEADH" => circular_head,
                "TAILW" | "TAILH" => circular_tail,
                _ => false,
            };
            if circular_end {
                extracted.value = Some(DescriptorValue::Real(0.0));
                extracted.status = AttributeExtractionStatus::RuntimeDerived {
                    evaluator: "bran_circular_end_dimensions".into(),
                };
                resolved += 1;
                continue;
            }

            let (value, evaluator) = match extracted.name.as_str() {
                "INCO" => (
                    DescriptorValue::Text(String::new()),
                    "design_qrofcn_absent_internal_points",
                ),
                "RLST" | "RLSTOR" => (DescriptorValue::Unset, "design_qrosru_absent_saved_rules"),
                _ => continue,
            };
            extracted.value = Some(value);
            extracted.status = AttributeExtractionStatus::RuntimeDerived {
                evaluator: evaluator.into(),
            };
            resolved += 1;
        }
        resolved
    }

    /// Merge logical order/metadata with physical descriptors by hash.
    ///
    /// Catalog rows remain in live-E3D order. Descriptors absent from the
    /// catalog are appended in physical order. Duplicate hashes are paired in
    /// occurrence order rather than collapsed.
    pub fn reconcile<'a>(&'a self, template: &'a NounTemplate) -> ReconciledNoun<'a> {
        let noun = self.noun(template.noun_hash);
        let mut by_hash: FxHashMap<u32, VecDeque<(usize, &TemplateAttr)>> = FxHashMap::default();
        for (ordinal, descriptor) in template.attrs.iter().enumerate() {
            by_hash
                .entry(descriptor.hash)
                .or_default()
                .push_back((ordinal, descriptor));
        }

        let mut attributes = Vec::new();
        if let Some(noun) = noun {
            for (ordinal, catalog) in noun.attrs.iter().enumerate() {
                let physical = by_hash.get_mut(&catalog.hash).and_then(VecDeque::pop_front);
                attributes.push(ReconciledAttribute {
                    source: if physical.is_some() {
                        ReconciledSource::CatalogAndDescriptor
                    } else {
                        ReconciledSource::CatalogOnly
                    },
                    catalog_ordinal: Some(ordinal),
                    descriptor_ordinal: physical.map(|(ordinal, _)| ordinal),
                    catalog: Some(catalog),
                    descriptor: physical.map(|(_, descriptor)| descriptor),
                    fields: self.attribute_fields(catalog.hash),
                });
            }
        }

        let mut remaining = by_hash
            .into_values()
            .flatten()
            .collect::<Vec<(usize, &TemplateAttr)>>();
        remaining.sort_by_key(|(ordinal, _)| *ordinal);
        for (ordinal, descriptor) in remaining {
            attributes.push(ReconciledAttribute {
                source: ReconciledSource::DescriptorOnly,
                catalog_ordinal: None,
                descriptor_ordinal: Some(ordinal),
                catalog: None,
                descriptor: Some(descriptor),
                fields: self.attribute_fields(descriptor.hash),
            });
        }

        ReconciledNoun { noun, attributes }
    }
}

/// attlib 目录值列里写的 noun 名字，是不是目录里这个 noun。
///
/// attlib 那一列存的是字串，写法不定：`GPART` 是全名，`PRTELEMENT` 比导出里的
/// `PRTELE` 长，`SPCOM` 又只是 `SPCOMPONENT` 的前缀。先认全等（全名或短名），再认
/// 前缀——两边谁长谁短都可能，但短的那个至少要 4 个字（E3D 短名的长度），免得
/// `SP` 这种碎片配上一串 noun。
fn noun_name_matches(noun: &CatalogNoun, written: &str) -> bool {
    if noun.noun == written || noun.short_name == written {
        return true;
    }
    let (short, long) = if noun.noun.len() <= written.len() {
        (noun.noun.as_str(), written)
    } else {
        (written, noun.noun.as_str())
    };
    short.len() >= 4 && long.starts_with(short)
}

fn positive_real(extraction: &ElementExtraction, name: &str) -> bool {
    extraction
        .attributes
        .iter()
        .find(|attribute| attribute.name == name)
        .is_some_and(|attribute| is_positive_real(attribute.value.as_ref()))
}

fn text_value(extraction: &ElementExtraction, name: &str) -> Option<String> {
    extraction
        .attributes
        .iter()
        .find(|attribute| attribute.name == name)
        .and_then(|attribute| match attribute.value.as_ref() {
            Some(DescriptorValue::Text(value)) => Some(value.clone()),
            _ => None,
        })
}

fn is_positive_real(value: Option<&DescriptorValue>) -> bool {
    matches!(value, Some(DescriptorValue::Real(value)) if *value > 0.0)
}

/// The type's zero, with the descriptor settling any disagreement over what
/// the type is.
///
/// `DETA` is declared `BOOL` by the live catalog export, but every template
/// that carries it gives it a two-word reference slot, and `q att` prints
/// `Nulref` for a `GPART` that stores nothing — not `false`. The descriptor is
/// the one that describes the bytes, so where it states a shape the catalog's
/// type name contradicts, the shape wins.
fn type_zero(attribute: &CatalogAttribute, storage_type_code: u32) -> Option<DescriptorValue> {
    if !attribute.is_array
        && StorageShape::of(storage_type_code) == Some(StorageShape::Reference)
        && attribute.type_name != "ELEMENT"
    {
        return Some(DescriptorValue::RefNo(RefNo::new(0, 0)));
    }
    static_default_value(attribute)
}

fn static_default_value(attribute: &CatalogAttribute) -> Option<DescriptorValue> {
    if attribute.is_array {
        return Some(DescriptorValue::Unset);
    }

    match attribute.type_name.as_str() {
        "BOOL" => Some(DescriptorValue::Bool(false)),
        "INTEGER" => Some(DescriptorValue::Int(0)),
        "DOUBLE" => Some(DescriptorValue::Real(0.0)),
        "ELEMENT" => Some(DescriptorValue::RefNo(RefNo::new(0, 0))),
        // An empty word slot reads as zero, which E3D writes as `0` for some
        // attributes and `unset` for others; `unset` proper belongs to the
        // types that have no slot to be empty.
        "WORD" => Some(DescriptorValue::Word { raw: 0, text: None }),
        "STRING" | "DIRECTION" | "POSITION" | "DATETIME" => Some(DescriptorValue::Unset),
        _ => None,
    }
}

fn parse_fields_owned(fields: Value) -> Result<FxHashMap<u32, AttributeFieldRecord>, CatalogError> {
    let Value::Object(fields_obj) = fields else {
        return Err(CatalogError::ExpectedObject("attribute fields"));
    };
    let mut parsed_fields =
        FxHashMap::with_capacity_and_hasher(fields_obj.len(), Default::default());
    for (hash_text, value) in fields_obj {
        let hash = hash_text
            .parse::<u32>()
            .map_err(|_| CatalogError::InvalidFieldHash(hash_text))?;
        let Value::Object(mut obj) = value else {
            return Err(CatalogError::ExpectedObject("attribute field record"));
        };
        let name = take_string(&mut obj, "name", "attribute field record")?;
        let values = match obj.remove("f") {
            Some(Value::Object(map)) => map,
            _ => return Err(CatalogError::MissingField("attribute field record.f")),
        };
        if parsed_fields
            .insert(
                hash,
                AttributeFieldRecord {
                    name,
                    fields: values,
                },
            )
            .is_some()
        {
            return Err(CatalogError::DuplicateFieldHash(hash));
        }
    }
    Ok(parsed_fields)
}

fn parse_layout_owned(
    layout: Value,
) -> Result<(Vec<CatalogNoun>, FxHashMap<u32, usize>), CatalogError> {
    let Value::Array(items) = layout else {
        return Err(CatalogError::ExpectedArray("noun layout"));
    };
    let mut nouns = Vec::with_capacity(items.len());
    let mut noun_indices = FxHashMap::with_capacity_and_hasher(items.len(), Default::default());
    for value in items {
        let noun = parse_noun_owned(value)?;
        let noun_hash = noun.noun_hash;
        if noun_indices.insert(noun_hash, nouns.len()).is_some() {
            return Err(CatalogError::DuplicateNounHash(noun_hash));
        }
        nouns.push(noun);
    }
    Ok((nouns, noun_indices))
}

fn parse_noun_owned(value: Value) -> Result<CatalogNoun, CatalogError> {
    let Value::Object(mut obj) = value else {
        return Err(CatalogError::ExpectedObject("noun"));
    };
    let noun = take_string(&mut obj, "noun", "noun")?;
    let attrs_arr = match obj.remove("attrs") {
        Some(Value::Array(arr)) => arr,
        _ => return Err(CatalogError::MissingField("noun.attrs")),
    };
    let mut attrs = Vec::with_capacity(attrs_arr.len());
    for attr in attrs_arr {
        attrs.push(parse_attribute_owned(attr)?);
    }
    let db_types_arr = match obj.remove("dbTypes") {
        Some(Value::Array(arr)) => arr,
        _ => return Err(CatalogError::MissingField("noun.dbTypes")),
    };
    let mut db_types = Vec::with_capacity(db_types_arr.len());
    for value in db_types_arr {
        db_types.push(number_value(&value, "noun.dbTypes")?);
    }
    Ok(CatalogNoun {
        noun_hash: take_number(&mut obj, "hash", "noun")?,
        noun,
        short_name: take_string(&mut obj, "short", "noun")?,
        base: take_string(&mut obj, "base", "noun")?,
        hard: take_string(&mut obj, "hard", "noun")?,
        is_udet: take_boolean(&mut obj, "isUdet", "noun")?,
        is_pseudo: take_boolean(&mut obj, "isPseudo", "noun")?,
        is_world: take_boolean(&mut obj, "isWorld", "noun")?,
        is_primary: take_boolean(&mut obj, "isPrimary", "noun")?,
        visible: take_boolean(&mut obj, "visible", "noun")?,
        db_types,
        attrs,
    })
}

fn parse_attribute_owned(value: Value) -> Result<CatalogAttribute, CatalogError> {
    let Value::Object(mut obj) = value else {
        return Err(CatalogError::ExpectedObject("attribute"));
    };
    Ok(CatalogAttribute {
        name: take_string(&mut obj, "name", "attribute")?,
        hash: take_number(&mut obj, "hash", "attribute")?,
        type_code: take_number(&mut obj, "type", "attribute")?,
        type_name: take_string(&mut obj, "typeName", "attribute")?,
        is_array: take_boolean(&mut obj, "isArray", "attribute")?,
        max_size: take_number(&mut obj, "maxSize", "attribute")?,
        true_size: take_number(&mut obj, "trueSize", "attribute")?,
        is_uda: take_boolean(&mut obj, "isUda", "attribute")?,
        is_pseudo: take_boolean(&mut obj, "isPseudo", "attribute")?,
        hidden: take_boolean(&mut obj, "hidden", "attribute")?,
        no_claim: take_boolean(&mut obj, "noClaim", "attribute")?,
        default_probe: take_string(&mut obj, "def", "attribute")?,
    })
}

fn take_string(
    obj: &mut Map<String, Value>,
    key: &'static str,
    context: &'static str,
) -> Result<String, CatalogError> {
    match obj.remove(key) {
        Some(Value::String(s)) => Ok(s),
        _ => Err(CatalogError::WrongFieldType {
            context,
            key,
            expected: "string",
        }),
    }
}

fn take_boolean(
    obj: &mut Map<String, Value>,
    key: &'static str,
    context: &'static str,
) -> Result<bool, CatalogError> {
    match obj.get(key).and_then(Value::as_bool) {
        Some(flag) => Ok(flag),
        None => Err(CatalogError::WrongFieldType {
            context,
            key,
            expected: "boolean",
        }),
    }
}

fn take_number(
    obj: &mut Map<String, Value>,
    key: &'static str,
    context: &'static str,
) -> Result<u32, CatalogError> {
    let val = obj.get(key).ok_or(CatalogError::WrongFieldType {
        context,
        key,
        expected: "u32",
    })?;
    number_value(val, context)
}

fn number_value(value: &Value, context: &'static str) -> Result<u32, CatalogError> {
    value
        .as_u64()
        .and_then(|value| u32::try_from(value).ok())
        .ok_or(CatalogError::InvalidNumber(context))
}

#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    #[error("read catalog {path}: {source}")]
    Read {
        path: String,
        source: std::io::Error,
    },
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("expected JSON array for {0}")]
    ExpectedArray(&'static str),
    #[error("expected JSON object for {0}")]
    ExpectedObject(&'static str),
    #[error("missing required catalog field {0}")]
    MissingField(&'static str),
    #[error("{context}.{key} must be a {expected}")]
    WrongFieldType {
        context: &'static str,
        key: &'static str,
        expected: &'static str,
    },
    #[error("{0} must be an unsigned 32-bit integer")]
    InvalidNumber(&'static str),
    #[error("invalid decimal attribute-field hash key {0}")]
    InvalidFieldHash(String),
    #[error("duplicate noun hash 0x{0:08X}")]
    DuplicateNounHash(u32),
    #[error("duplicate attribute-field hash 0x{0:08X}")]
    DuplicateFieldHash(u32),
    #[error("{noun}.{attribute} (0x{hash:08X}) is absent from noun_attr_fields.json")]
    MissingAttributeFields {
        noun: String,
        attribute: String,
        hash: u32,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::template::TemplateAttr;
    use e3d_attlib::db1_hash;

    const LAYOUT: &str = r#"[{"noun":"TEST TYPE","short":"TEST","hash":939107,"base":"BASE","hard":"HARD","isUdet":false,"isPseudo":false,"isWorld":false,"isPrimary":true,"visible":true,"dbTypes":[1,2],"attrs":[{"name":"B","hash":2,"type":1,"typeName":"INTEGER","isArray":false,"maxSize":1,"trueSize":0,"isUda":false,"isPseudo":false,"hidden":false,"noClaim":false,"def":"i:0"},{"name":"A","hash":1,"type":5,"typeName":"BOOLEAN","isArray":false,"maxSize":1,"trueSize":0,"isUda":false,"isPseudo":false,"hidden":true,"noClaim":true,"def":"b:false"}]}]"#;
    const FIELDS: &str = r#"{"1":{"name":"A","f":{"DCHC":{"i":7}}},"2":{"name":"B","f":{"DCHC":{"i":0},"EXTRA":{"s":"kept"}}},"3":{"name":"C","f":{}}}"#;

    #[test]
    fn parses_order_and_preserves_all_field_values() {
        let catalog = NounCatalog::parse(LAYOUT, FIELDS).unwrap();
        let noun = catalog.noun(db1_hash("TEST")).unwrap();
        assert_eq!(
            noun.attrs
                .iter()
                .map(|attr| attr.name.as_str())
                .collect::<Vec<_>>(),
            ["B", "A"]
        );
        assert_eq!(
            catalog.attribute_fields(2).unwrap().fields["EXTRA"]["s"],
            "kept"
        );
    }

    #[test]
    fn reconciliation_keeps_catalog_order_and_appends_physical_only() {
        let catalog = NounCatalog::parse(LAYOUT, FIELDS).unwrap();
        let mut template = NounTemplate::new(db1_hash("TEST"));
        template.attrs = vec![TemplateAttr::single_word(1), TemplateAttr::single_word(3)];
        let merged = catalog.reconcile(&template);
        assert_eq!(merged.attributes.len(), 3);
        assert_eq!(merged.attributes[0].catalog.unwrap().name, "B");
        assert_eq!(merged.attributes[0].source, ReconciledSource::CatalogOnly);
        assert_eq!(merged.attributes[1].catalog.unwrap().name, "A");
        assert_eq!(
            merged.attributes[1].source,
            ReconciledSource::CatalogAndDescriptor
        );
        assert_eq!(merged.attributes[2].descriptor.unwrap().hash, 3);
        assert_eq!(
            merged.attributes[2].source,
            ReconciledSource::DescriptorOnly
        );
    }

    #[test]
    fn descriptor_only_noun_stays_extractable_without_catalog_entry() {
        let catalog = NounCatalog::parse(LAYOUT, FIELDS).unwrap();
        let mut template = NounTemplate::new(db1_hash("DBMDAT"));
        template.attrs = vec![TemplateAttr::single_word(3)];
        let merged = catalog.reconcile(&template);
        assert!(merged.noun.is_none());
        assert_eq!(
            merged.attributes[0].source,
            ReconciledSource::DescriptorOnly
        );
    }

    fn catalog_attribute(
        type_name: &str,
        is_array: bool,
        is_pseudo: bool,
        probe: &str,
    ) -> CatalogAttribute {
        CatalogAttribute {
            name: "X".into(),
            hash: 1,
            type_code: 0,
            type_name: type_name.into(),
            is_array,
            max_size: 1,
            true_size: 0,
            is_uda: false,
            is_pseudo,
            hidden: false,
            no_claim: false,
            default_probe: probe.into(),
        }
    }

    #[test]
    fn static_defaults_preserve_e3d_unset_zero_false_and_nulref_distinctions() {
        assert_eq!(
            static_default_value(&catalog_attribute("STRING", false, false, "e2/153")),
            Some(DescriptorValue::Unset)
        );
        assert_eq!(
            static_default_value(&catalog_attribute("INTEGER", false, false, "i:0")),
            Some(DescriptorValue::Int(0))
        );
        assert_eq!(
            static_default_value(&catalog_attribute("BOOL", false, false, "e2/153")),
            Some(DescriptorValue::Bool(false))
        );
        assert_eq!(
            static_default_value(&catalog_attribute("DOUBLE", false, false, "e2/153")),
            Some(DescriptorValue::Real(0.0))
        );
        assert_eq!(
            static_default_value(&catalog_attribute("ELEMENT", false, false, "e2/153")),
            Some(DescriptorValue::RefNo(RefNo::new(0, 0)))
        );
        assert_eq!(
            static_default_value(&catalog_attribute("INTEGER", true, false, "i:0")),
            Some(DescriptorValue::Unset)
        );
        // A word slot with nothing in it holds zero rather than `unset`, and
        // E3D spells that zero `0` on `NAPP` and `unset` on `QTYPE`.
        assert_eq!(
            static_default_value(&catalog_attribute("WORD", false, false, "i:0")),
            Some(DescriptorValue::Word { raw: 0, text: None })
        );
        // The default belongs to the type: an attribute the catalog says
        // defaults to `ANY` still reads as an empty slot, because `q att`
        // never printed a declared default for an element storing nothing.
        assert_eq!(
            static_default_value(&catalog_attribute("WORD", false, false, "i:550045")),
            Some(DescriptorValue::Word { raw: 0, text: None })
        );
        assert_eq!(
            static_default_value(&catalog_attribute("INTEGER", false, false, "i:2")),
            Some(DescriptorValue::Int(0))
        );
    }

    #[test]
    fn a_reference_slot_defaults_to_nulref_whatever_the_catalog_calls_the_type() {
        // Storage type 4 is a two-word RefNo. `DETA` reaches it while the
        // catalog calls the attribute `BOOL`, and `q att` prints `Nulref`.
        assert_eq!(
            type_zero(&catalog_attribute("BOOL", false, false, "e2/153"), 4),
            Some(DescriptorValue::RefNo(RefNo::new(0, 0)))
        );
        // Nothing changes for a slot the descriptor agrees about, nor for an
        // array, whose absence stays `unset`.
        assert_eq!(
            type_zero(&catalog_attribute("BOOL", false, false, "e2/153"), 5),
            Some(DescriptorValue::Bool(false))
        );
        assert_eq!(
            type_zero(&catalog_attribute("BOOL", true, false, "e2/153"), 4),
            Some(DescriptorValue::Unset)
        );
    }

    #[test]
    fn circular_end_rule_does_not_claim_absent_or_zero_bore() {
        assert!(!is_positive_real(None));
        assert!(!is_positive_real(Some(&DescriptorValue::Real(0.0))));
        assert!(!is_positive_real(Some(&DescriptorValue::Unset)));
        assert!(is_positive_real(Some(&DescriptorValue::Real(50.0))));
    }

    #[test]
    fn attlib_written_noun_names_match_by_full_short_or_prefix_only_when_long_enough() {
        let noun = |full: &str, short: &str| CatalogNoun {
            noun: full.into(),
            short_name: short.into(),
            noun_hash: db1_hash(short),
            base: String::new(),
            hard: String::new(),
            is_udet: false,
            is_pseudo: false,
            is_world: false,
            is_primary: true,
            visible: true,
            db_types: vec![2],
            attrs: Vec::new(),
        };
        let spco = noun("SPCOMPONENT", "SPCO");
        assert!(noun_name_matches(&spco, "SPCOM"));
        assert!(noun_name_matches(&spco, "SPCO"));
        assert!(noun_name_matches(&spco, "SPCOMPONENT"));
        assert!(!noun_name_matches(&spco, "SP"));
        assert!(!noun_name_matches(&spco, "SPEC"));
        let prtele = noun("PRTELE", "PRTELE");
        assert!(noun_name_matches(&prtele, "PRTELEMENT"));
        assert!(!noun_name_matches(&noun("PRTWLD", "PRTWLD"), "PRTELEMENT"));
        assert!(!noun_name_matches(&noun("BRANCH", "BRAN"), "GPART"));
    }

    /// e3d31 的真目录 + 真 attlib：565843 只在 SPCO / GPART / PRTELE 上改叫 `DETR`，
    /// 抬头 `Detref`；BRAN 上照旧是 `DETA`。抽取件里那一格随之改名，hash 与值不动。
    /// （2026-09-19 活 E3D 定标，见 `apply_attlib_storage_aliases` 的文档。）
    #[test]
    fn shared_storage_id_565843_is_detref_on_the_catalogue_nouns_only() {
        let pack = concat!(env!("CARGO_MANIFEST_DIR"), "/schema/e3d31");
        let layout = format!("{pack}/catalog/noun_layout.json");
        let fields = format!("{pack}/catalog/noun_attr_fields.json");
        let attlib_path = format!("{pack}/binaries/attlib.dat");
        if [&layout, &fields, &attlib_path]
            .iter()
            .any(|path| !Path::new(path).is_file())
        {
            eprintln!("skip: schema pack files missing under {pack}");
            return;
        }
        let attlib = e3d_attlib::AttlibData::parse_file(&attlib_path).unwrap();
        let metadata =
            crate::attlib_metadata::AttributeMetadataCatalog::parse_file(&attlib_path, &attlib)
                .unwrap();
        let mut catalog = NounCatalog::read(&layout, &fields).unwrap();
        let deta = db1_hash("DETA");
        let detr = db1_hash("DETR");
        assert_eq!(catalog.query_heading(deta), Some("Detail"));
        assert_eq!(catalog.query_heading(detr), None, "导出里本来就没有 DETR");

        assert_eq!(catalog.apply_attlib_storage_aliases(&attlib, &metadata), 3);
        for short in ["SPCO", "GPART", "PRTELE"] {
            let noun = catalog
                .nouns
                .iter()
                .find(|noun| noun.short_name == short)
                .unwrap();
            let alias = catalog.storage_alias(noun.noun_hash, deta).unwrap();
            assert_eq!(
                (
                    alias.name.as_str(),
                    alias.attribute_hash,
                    alias.heading.as_str()
                ),
                ("DETR", detr, "Detref"),
                "{short}"
            );
        }
        for short in ["BRAN", "PRTWLD"] {
            let noun = catalog
                .nouns
                .iter()
                .find(|noun| noun.short_name == short)
                .unwrap();
            assert!(
                catalog.storage_alias(noun.noun_hash, deta).is_none(),
                "{short}"
            );
        }
        assert_eq!(catalog.query_heading(deta), Some("Detail"));
        assert_eq!(catalog.query_heading(detr), Some("Detref"));

        let spco = catalog
            .nouns
            .iter()
            .find(|noun| noun.short_name == "SPCO")
            .unwrap()
            .noun_hash;
        let descriptor = TemplateAttr::single_word(deta);
        let mut extraction = ElementExtraction {
            refno: RefNo::new(15192, 60087),
            owner: RefNo::new(15192, 1),
            noun_hash: spco,
            noun_name: Some("SPCO".into()),
            implicit_word_count: 0,
            format_word_10: 0,
            layout: crate::record::template::StorageLayout::Compact,
            attributes: vec![ExtractedAttribute {
                hash: deta,
                name: "DETA".into(),
                storage_type_code: 4,
                semantic_type_code: Some(4),
                semantic_size: Some(1),
                semantics: None,
                layout: crate::record::template::StorageLayout::Compact,
                storage: descriptor.storage(crate::record::template::StorageLayout::Compact),
                status: AttributeExtractionStatus::Decoded,
                value: Some(DescriptorValue::RefNo(RefNo::new(15192, 54179))),
            }],
            attr_index: Default::default(),
        };
        assert_eq!(catalog.apply_storage_aliases(&mut extraction), 1);
        let row = &extraction.attributes[0];
        assert_eq!(row.name, "DETR");
        assert_eq!(row.hash, deta);
        assert_eq!(
            row.value,
            Some(DescriptorValue::RefNo(RefNo::new(15192, 54179)))
        );
        assert_eq!(
            catalog.apply_storage_aliases(&mut extraction),
            0,
            "再跑一遍不重复计数"
        );

        extraction.noun_hash = db1_hash("BRAN");
        extraction.attributes[0].name = "DETA".into();
        assert_eq!(
            catalog.apply_storage_aliases(&mut extraction),
            0,
            "BRAN 上不改"
        );
    }

    #[test]
    fn enrich_extraction_runs_aliases_and_defaults_in_order() {
        let deta = db1_hash("DETA");
        let spref_hash = db1_hash("SPREF");
        let atta_hash = db1_hash("ATTA");
        let layout = format!(
            r#"[{{"noun":"ATTA","short":"ATTA","hash":{atta_hash},"base":"BASE","hard":"HARD","isUdet":false,"isPseudo":false,"isWorld":false,"isPrimary":true,"visible":true,"dbTypes":[1],"attrs":[{{"name":"DETA","hash":{deta},"type":4,"typeName":"REF","isArray":false,"maxSize":1,"trueSize":0,"isUda":false,"isPseudo":false,"hidden":false,"noClaim":false,"def":""}},{{"name":"SPREF","hash":{spref_hash},"type":4,"typeName":"REF","isArray":false,"maxSize":1,"trueSize":0,"isUda":false,"isPseudo":true,"hidden":false,"noClaim":false,"def":""}}]}}]"#
        );
        let fields = format!(
            r#"{{"{deta}":{{"name":"DETA","f":{{}}}},"{spref_hash}":{{"name":"SPREF","f":{{}}}}}}"#
        );
        let mut catalog = NounCatalog::parse(&layout, &fields).unwrap();
        catalog.storage_aliases.insert(
            (atta_hash, deta),
            StorageAlias {
                name: "DETR".into(),
                attribute_hash: db1_hash("DETR"),
                heading: "Detref".into(),
            },
        );
        let deta_desc = TemplateAttr::single_word(deta);
        let spref_desc = TemplateAttr::single_word(spref_hash);
        let mut extraction = ElementExtraction {
            refno: RefNo::new(24_384, 2),
            owner: RefNo::new(24_384, 1),
            noun_hash: atta_hash,
            noun_name: Some("ATTA".into()),
            implicit_word_count: 0,
            format_word_10: 0,
            layout: crate::record::template::StorageLayout::Compact,
            attributes: vec![
                ExtractedAttribute {
                    hash: deta,
                    name: "DETA".into(),
                    storage_type_code: 4,
                    semantic_type_code: Some(4),
                    semantic_size: Some(1),
                    semantics: None,
                    layout: crate::record::template::StorageLayout::Compact,
                    storage: deta_desc.storage(crate::record::template::StorageLayout::Compact),
                    status: AttributeExtractionStatus::NonImplicit,
                    value: None,
                },
                ExtractedAttribute {
                    hash: spref_hash,
                    name: "SPREF".into(),
                    storage_type_code: 4,
                    semantic_type_code: Some(4),
                    semantic_size: Some(1),
                    semantics: None,
                    layout: crate::record::template::StorageLayout::Compact,
                    storage: spref_desc.storage(crate::record::template::StorageLayout::Compact),
                    status: AttributeExtractionStatus::NonImplicit,
                    value: None,
                },
            ],
            attr_index: Default::default(),
        };
        assert_eq!(catalog.enrich_extraction(&mut extraction), 3);
        assert_eq!(extraction.attributes[0].name, "DETR");
        assert_eq!(
            extraction.attributes[0].status,
            AttributeExtractionStatus::CatalogDefault
        );
        assert_eq!(
            extraction.attributes[1].status,
            AttributeExtractionStatus::CatalogDefault
        );
    }

    #[test]
    fn find_attribute_resolves_aliases_and_derived_attrs_when_indexed() {
        let deta = db1_hash("DETA");
        let name_hash = db1_hash("NAME");
        let atta_hash = db1_hash("ATTA");
        let layout = format!(
            r#"[{{"noun":"ATTA","short":"ATTA","hash":{atta_hash},"base":"BASE","hard":"HARD","isUdet":false,"isPseudo":false,"isWorld":false,"isPrimary":true,"visible":true,"dbTypes":[1],"attrs":[{{"name":"DETA","hash":{deta},"type":4,"typeName":"REF","isArray":false,"maxSize":1,"trueSize":0,"isUda":false,"isPseudo":false,"hidden":false,"noClaim":false,"def":""}},{{"name":"NAME","hash":{name_hash},"type":3,"typeName":"TEXT","isArray":false,"maxSize":12,"trueSize":0,"isUda":false,"isPseudo":false,"hidden":false,"noClaim":false,"def":""}}]}}]"#
        );
        let fields = format!(
            r#"{{"{deta}":{{"name":"DETA","f":{{}}}},"{name_hash}":{{"name":"NAME","f":{{}}}}}}"#
        );
        let mut catalog = NounCatalog::parse(&layout, &fields).unwrap();
        catalog.storage_aliases.insert(
            (atta_hash, deta),
            StorageAlias {
                name: "DETR".into(),
                attribute_hash: db1_hash("DETR"),
                heading: "Detref".into(),
            },
        );
        let deta_desc = TemplateAttr::single_word(deta);
        let name_desc = TemplateAttr::single_word(name_hash);
        let template_attrs = vec![deta_desc.clone(), name_desc.clone()];
        let index = std::sync::Arc::new(
            crate::record::descriptor::TemplateAttrIndex::build(
                atta_hash,
                &template_attrs,
                None,
            ),
        );

        let mut extraction = ElementExtraction {
            refno: RefNo::new(24_384, 2),
            owner: RefNo::new(24_384, 1),
            noun_hash: atta_hash,
            noun_name: Some("ATTA".into()),
            implicit_word_count: 0,
            format_word_10: 0,
            layout: crate::record::template::StorageLayout::Compact,
            attributes: vec![
                ExtractedAttribute {
                    hash: deta,
                    name: "DETA".into(),
                    storage_type_code: 4,
                    semantic_type_code: Some(4),
                    semantic_size: Some(1),
                    semantics: None,
                    layout: crate::record::template::StorageLayout::Compact,
                    storage: deta_desc.storage(crate::record::template::StorageLayout::Compact),
                    status: AttributeExtractionStatus::NonImplicit,
                    value: None,
                },
                ExtractedAttribute {
                    hash: name_hash,
                    name: "NAME".into(),
                    storage_type_code: 3,
                    semantic_type_code: Some(3),
                    semantic_size: Some(12),
                    semantics: None,
                    layout: crate::record::template::StorageLayout::Compact,
                    storage: name_desc.storage(crate::record::template::StorageLayout::Compact),
                    status: AttributeExtractionStatus::Decoded,
                    value: Some(DescriptorValue::Text("/*".into())),
                },
            ],
            attr_index: crate::record::descriptor::AttrIndexSlot(Some(index.clone())),
        };

        assert_eq!(catalog.enrich_extraction(&mut extraction), 2);
        assert_eq!(extraction.find_attribute("DETR").map(|a| a.name.as_str()), Some("DETR"));
        assert!(extraction.find_attribute("DETA").is_none());

        let uda_hash = db1_hash("UDA");
        let udna_hash = db1_hash("UDNA");
        let mut uda_ext = ElementExtraction {
            refno: RefNo::new(24_384, 3),
            owner: RefNo::new(24_384, 1),
            noun_hash: uda_hash,
            noun_name: Some("UDA".into()),
            implicit_word_count: 0,
            format_word_10: 0,
            layout: crate::record::template::StorageLayout::Compact,
            attributes: vec![
                ExtractedAttribute {
                    hash: deta,
                    name: "DETA".into(),
                    storage_type_code: 4,
                    semantic_type_code: Some(4),
                    semantic_size: Some(1),
                    semantics: None,
                    layout: crate::record::template::StorageLayout::Compact,
                    storage: deta_desc.storage(crate::record::template::StorageLayout::Compact),
                    status: AttributeExtractionStatus::NonImplicit,
                    value: None,
                },
                ExtractedAttribute {
                    hash: name_hash,
                    name: "NAME".into(),
                    storage_type_code: 3,
                    semantic_type_code: Some(3),
                    semantic_size: Some(12),
                    semantics: None,
                    layout: crate::record::template::StorageLayout::Compact,
                    storage: name_desc.storage(crate::record::template::StorageLayout::Compact),
                    status: AttributeExtractionStatus::Decoded,
                    value: Some(DescriptorValue::Text("MYUDA".into())),
                },
            ],
            attr_index: crate::record::descriptor::AttrIndexSlot(Some(index)),
        };
        let derived_layout = format!(
            r#"[{{"noun":"UDA","short":"UDA","hash":{uda_hash},"base":"BASE","hard":"HARD","isUdet":false,"isPseudo":false,"isWorld":false,"isPrimary":true,"visible":true,"dbTypes":[7],"attrs":[{{"name":"UDNA","hash":{udna_hash},"type":3,"typeName":"TEXT","isArray":false,"maxSize":12,"trueSize":0,"isUda":false,"isPseudo":true,"hidden":false,"noClaim":false,"def":""}}]}}]"#
        );
        let derived_fields = format!(r#"{{"{udna_hash}":{{"name":"UDNA","f":{{}}}}}}"#);
        let derived_catalog = NounCatalog::parse(&derived_layout, &derived_fields).unwrap();
        assert_eq!(derived_catalog.enrich_extraction(&mut uda_ext), 1);
        assert_eq!(uda_ext.find_attribute("UDNA").map(|a| a.name.as_str()), Some("UDNA"));
    }
}

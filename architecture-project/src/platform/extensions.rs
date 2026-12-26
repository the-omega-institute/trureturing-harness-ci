//! Evidence for the supported BCL conversions and overloads. Resolve signature
//! tokens inside each authenticated image. Only the framework can supply them.
use super::Assembly;
use crate::{Result, policy};
use cildec::{CodedIndex, Metadata, Rid, TableId, Token, compressed, tables::TypeRefRow};
use std::collections::{HashMap, HashSet};

const CORE: &str = "System.Private.CoreLib";
const RUNTIME: &str = "System.Runtime";
const COLLECTIONS: &str = "System.Collections";
const IMMUTABLE: &str = "System.Collections.Immutable";
const LINQ: &str = "System.Linq";

const COMPARER: &str = "System.StringComparer";
const COMPARISON: &str = "System.StringComparison";
const ARRAY: &str = "System.Collections.Immutable.ImmutableArray`1";
const SET: &str = "System.Collections.Generic.HashSet`1";
const READ_ONLY: &str = "System.Collections.Generic.IReadOnlySet`1";
const SEQUENCE: &str = "System.Collections.Generic.IEnumerable`1";
const EQUALITY: &str = "System.Collections.Generic.IEqualityComparer`1";
const EXTENSION: &str = "System.Runtime.CompilerServices.ExtensionAttribute";
const RUNTIME_TYPES: &[&str] = &[
    "System.Object",
    "System.ValueType",
    SEQUENCE,
    EQUALITY,
    EXTENSION,
    "System.Func`2",
    "System.Func`3",
    "System.Span`1",
    "System.ReadOnlySpan`1",
];

/// Facts about framework definitions. Source applicability and lexical
/// ownership are separate decisions made by the caller.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ExtensionFacts {
    pub string_comparison_ordinal: bool,
    pub string_starts_with: bool,
    pub immutable_enumerable: bool,
    pub hash_set_read_only: bool,
    pub string_comparer_ordinal: bool,
    pub enumerable_select: bool,
    pub immutable_select: bool,
    pub to_immutable_array: bool,
    pub to_hash_set: bool,
}

#[derive(Default, Debug)]
pub(super) struct Evidence {
    facts: ExtensionFacts,
    runtime: bool,
    collections: bool,
    error: Option<String>,
}

impl Evidence {
    pub(super) fn observe(&mut self, mut image: Image<'_, '_>) {
        if self.error.is_none()
            && let Err(error) = image.inspect(self)
        {
            self.error = Some(format!("{}: {error}", image.owner));
        }
    }

    pub(super) fn facts(&self) -> std::result::Result<ExtensionFacts, String> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        let f = self.facts;
        if !policy::complete_extensions(
            self.runtime,
            self.collections,
            &[
                f.string_comparison_ordinal,
                f.string_starts_with,
                f.immutable_enumerable,
                f.hash_set_read_only,
                f.string_comparer_ordinal,
                f.enumerable_select,
                f.immutable_select,
                f.to_immutable_array,
                f.to_hash_set,
            ],
        ) {
            return Err("Incomplete framework extension metadata.".into());
        }
        Ok(f)
    }
}

// TypeDef and forwarder IDs are local to this one image and never escape it.
pub(super) struct Image<'m, 'a> {
    metadata: &'m Metadata<'a>,
    owner: &'m str,
    framework: &'m [Assembly<'m>],
    symbols: HashMap<String, Token>,
    ambiguous: bool,
}

impl<'m, 'a> Image<'m, 'a> {
    pub(super) fn new(
        metadata: &'m Metadata<'a>,
        owner: &'m str,
        framework: &'m [Assembly<'m>],
    ) -> Option<Self> {
        if framework.is_empty() || !matches!(owner, CORE | RUNTIME | COLLECTIONS | LINQ | IMMUTABLE)
        {
            return None;
        }
        Some(Self {
            metadata,
            owner,
            framework,
            symbols: HashMap::new(),
            ambiguous: false,
        })
    }

    pub(super) fn definition(&mut self, name: &str, id: u32) {
        self.symbols
            .insert(name.to_owned(), Token::new(TableId::TypeDef, id));
    }

    pub(super) fn forwarder(&mut self, ns: &str, name: &str, target: Token) {
        if matches!(self.owner, RUNTIME | COLLECTIONS) {
            let full = format!("{ns}.{name}");
            if (RUNTIME_TYPES.contains(&full.as_str()) || full == SET)
                && self.symbols.insert(full, target).is_some()
            {
                self.ambiguous = true;
            }
        }
    }

    fn token(&self, name: &str) -> Result<Token> {
        self.symbols
            .get(name)
            .copied()
            .ok_or_else(|| format!("Missing framework type {name}.").into())
    }

    // A decoded token carries only a 24-bit row ID. Do not accept a larger
    // coded index that aliases a supported row after truncation.
    fn check_index(
        &self,
        table: TableId,
        id: u32,
        column: usize,
        kind: CodedIndex,
        token: Token,
    ) -> Result<()> {
        if kind.encode(token) != Some(self.metadata.tables().raw_column(table, id, column)?) {
            return Err(format!("Invalid {table:?} index at row {id}.").into());
        }
        Ok(())
    }

    // The reference must identify the authenticated destination, including
    // version, culture and public key token. The selection is checked in full
    // before the observations can be returned, regardless of file order.
    fn destination(&self, scope: Token, expected: &str) -> Result<()> {
        if scope.table() != Some(TableId::AssemblyRef) {
            return Err("Unsupported reference scope.".into());
        }
        let row = self.metadata.tables().assembly_ref(scope.rid())?;
        let strings = self.metadata.strings();
        let key = self.metadata.blobs().get(row.public_key_or_token)?;
        if strings.str(row.name)? != expected
            || row.flags != 0
            || !strings.str(row.culture)?.is_empty()
            || key.len() != 8
        {
            return Err(format!("Invalid reference to {expected}.").into());
        }
        let token = key.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let identity = format!(
            "{expected}, Version={}.{}.{}.{}, Culture=neutral, PublicKeyToken={token}",
            row.major_version, row.minor_version, row.build_number, row.revision_number
        );
        if !self.framework.iter().any(|a| a.identity == identity) {
            return Err(format!("Unresolved framework reference to {identity}.").into());
        }
        Ok(())
    }

    fn inspect(&mut self, result: &mut Evidence) -> Result<()> {
        let t = self.metadata.tables();
        if self.ambiguous
            || [
                TableId::MethodPtr,
                TableId::FieldPtr,
                TableId::PropertyPtr,
                TableId::ParamPtr,
            ]
            .into_iter()
            .any(|id| t.row_count(id) != 0)
        {
            return Err("Ambiguous or indirect member ownership.".into());
        }
        match self.owner {
            RUNTIME => {
                for ty in RUNTIME_TYPES {
                    self.destination(self.token(ty)?, CORE)?;
                }
                result.runtime = true;
            }
            COLLECTIONS => {
                self.destination(self.token(SET)?, CORE)?;
                result.collections = true;
            }
            CORE => self.core(&mut result.facts)?,
            LINQ | IMMUTABLE => {
                let s = self.metadata.strings();
                for (id, row) in t.iter::<TypeRefRow>() {
                    let row = row?;
                    let name = format!("{}.{}", s.str(row.type_namespace)?, s.str(row.type_name)?);
                    let scope = if RUNTIME_TYPES.contains(&name.as_str()) {
                        RUNTIME
                    } else if name == SET {
                        COLLECTIONS
                    } else {
                        continue;
                    };
                    if s.str(row.type_name)?.contains('.') {
                        return Err("Invalid framework TypeRef name.".into());
                    }
                    self.check_index(
                        TableId::TypeRef,
                        id,
                        0,
                        CodedIndex::ResolutionScope,
                        row.resolution_scope,
                    )?;
                    self.destination(row.resolution_scope, scope)?;
                    if self
                        .symbols
                        .insert(name, Token::new(TableId::TypeRef, id))
                        .is_some()
                    {
                        return Err("Ambiguous framework TypeRef.".into());
                    }
                }
                if !self.extension_attribute(Token::new(TableId::Assembly, 1))? {
                    return Err("Missing assembly extension attribute.".into());
                }
                if self.owner == LINQ {
                    self.linq(&mut result.facts)?;
                } else {
                    self.immutable(&mut result.facts)?;
                }
            }
            _ => return Err("Unexpected framework owner.".into()),
        }
        Ok(())
    }

    fn generics(&self, owner: Token, count: usize, variance: bool) -> Result<()> {
        let t = self.metadata.tables();
        let ids = t.generic_params(owner)?;
        if ids.len() != count {
            return Err("Wrong generic arity.".into());
        }
        for (index, id) in ids.into_iter().enumerate() {
            let p = t.generic_param(id)?;
            if p.number as usize != index
                || p.flags & 3 == 3
                || p.owner != owner
                || p.flags & (if variance { !0x23 } else { u16::MAX }) != 0
                || !t.generic_param_constraints(Rid::new(id))?.is_empty()
            {
                return Err("Unsupported generic parameter or constraint.".into());
            }
        }
        Ok(())
    }

    fn definition_id(&self, name: &str, base: Option<&str>, arity: usize) -> Result<Token> {
        let id = self.token(name)?;
        if id.table() != Some(TableId::TypeDef) {
            return Err("Expected local definition.".into());
        }
        let d = self.metadata.tables().type_def(id.rid())?;
        self.check_index(
            TableId::TypeDef,
            id.rid(),
            3,
            CodedIndex::TypeDefOrRef,
            d.extends,
        )?;
        let valid = match base {
            None => d.is_interface() && d.extends.is_null(),
            Some(parent) => !d.is_interface() && d.extends == self.token(parent)?,
        };
        if !valid {
            return Err(format!("Invalid definition of {name}.").into());
        }
        self.generics(
            id,
            arity,
            base.is_none() || base == Some("System.MulticastDelegate"),
        )?;
        Ok(id)
    }

    fn core(&self, f: &mut ExtensionFacts) -> Result<()> {
        for name in [SEQUENCE, EQUALITY, READ_ONLY] {
            self.definition_id(name, None, 1)?;
        }
        // Check Invoke as well as the constructed delegate name. In particular,
        // Func<T, U> must map !0 to !1 for the one-parameter selector.
        for (name, arity, invoke) in [
            ("System.Func`2", 2, vec![0x20, 1, 0x13, 1, 0x13, 0]),
            ("System.Func`3", 3, vec![0x20, 2, 0x13, 2, 0x13, 0, 0x13, 1]),
        ] {
            let delegate = self.definition_id(name, Some("System.MulticastDelegate"), arity)?;
            if !self.methods(delegate, "Invoke", false, &[invoke])? {
                return Err(format!("Unsupported {name} delegate signature.").into());
            }
        }
        self.definition_id(EXTENSION, Some("System.Attribute"), 0)?;
        for ty in ["System.ReadOnlySpan`1", "System.Span`1"] {
            self.definition_id(ty, Some("System.ValueType"), 1)?;
        }
        let set = self.definition_id(SET, Some("System.Object"), 1)?;
        f.hash_set_read_only = self.conversion(set, READ_ONLY, TYPE_ARG)?;
        let comparer = self.definition_id(COMPARER, Some("System.Object"), 0)?;
        f.string_comparer_ordinal =
            self.conversion(comparer, EQUALITY, &[STRING])? && self.ordinal_property(comparer)?;
        let comparison = self.definition_id(COMPARISON, Some("System.Enum"), 0)?;
        f.string_comparison_ordinal = self.ordinal_field(comparison)?;
        let string = self.definition_id("System.String", Some("System.Object"), 0)?;
        f.string_starts_with = self.starts_with(string, comparison)?;
        Ok(())
    }

    fn conversion(&self, owner: Token, interface: &str, arg: &[u8]) -> Result<bool> {
        let t = self.metadata.tables();
        let required = constructed(CLASS, self.token(interface)?, &[arg]);
        let byref_like = self.has_attribute(
            owner,
            "System.Runtime.CompilerServices.IsByRefLikeAttribute",
        )?;
        let mut matches = 0usize;
        for id in t.interface_impls(Rid::new(owner.rid()))? {
            let implementation = t.interface_impl(id)?.interface;
            self.check_index(
                TableId::InterfaceImpl,
                id,
                1,
                CodedIndex::TypeDefOrRef,
                implementation,
            )?;
            if implementation.table() == Some(TableId::TypeSpec) {
                let spec = t.type_spec(implementation.rid())?;
                let actual = self.metadata.blobs().get(spec.signature)?;
                if policy::direct_conversion(byref_like, actual, &required) {
                    matches += 1;
                }
            }
        }
        Ok(matches == 1)
    }

    fn attribute(&self, parent: Token, wanted: &str) -> Result<Option<Token>> {
        let t = self.metadata.tables();
        let strings = self.metadata.strings();
        let mut found = None;
        for id in t.custom_attributes(parent)? {
            let a = t.custom_attribute(id)?;
            self.check_index(
                TableId::CustomAttribute,
                id,
                1,
                CodedIndex::CustomAttributeType,
                a.constructor,
            )?;
            let (owner, method, signature) = match a.constructor.table() {
                Some(TableId::MethodDef) => {
                    let ctor = t.method_def(a.constructor.rid())?;
                    let owner = t
                        .type_of_method(Rid::new(a.constructor.rid()))?
                        .ok_or("Unowned constructor.")?;
                    (owner.token(), ctor.name, ctor.signature)
                }
                Some(TableId::MemberRef) => {
                    let ctor = t.member_ref(a.constructor.rid())?;
                    self.check_index(
                        TableId::MemberRef,
                        a.constructor.rid(),
                        0,
                        CodedIndex::MemberRefParent,
                        ctor.class,
                    )?;
                    (ctor.class, ctor.name, ctor.signature)
                }
                _ => return Err("Unsupported attribute constructor.".into()),
            };
            let (ns, name) = match owner.table() {
                Some(TableId::TypeDef) => {
                    let d = t.type_def(owner.rid())?;
                    (d.type_namespace, d.type_name)
                }
                Some(TableId::TypeRef) => {
                    let r = t.type_ref(owner.rid())?;
                    (r.type_namespace, r.type_name)
                }
                _ => return Err("Unsupported attribute owner.".into()),
            };
            if wanted.rsplit_once('.') != Some((strings.str(ns)?, strings.str(name)?)) {
                continue;
            }
            if found.replace(owner).is_some()
                || strings.str(method)? != ".ctor"
                || self.metadata.blobs().get(signature)? != [0x20, 0, 1]
                || self.metadata.blobs().get(a.value)? != [1, 0, 0, 0]
            {
                return Err(format!("Invalid {wanted}.").into());
            }
        }
        Ok(found)
    }

    fn has_attribute(&self, parent: Token, name: &str) -> Result<bool> {
        Ok(self.attribute(parent, name)?.is_some())
    }

    fn extension_attribute(&self, parent: Token) -> Result<bool> {
        Ok(self.attribute(parent, EXTENSION)? == Some(self.token(EXTENSION)?))
    }

    fn ordinary_params(&self, method: u32, count: usize) -> Result<bool> {
        let t = self.metadata.tables();
        let mut next = 1;
        let mut returned = false;
        for id in t.param_range(Rid::new(method))? {
            let p = t.param(id)?;
            if p.sequence == 0 && !returned && next == 1 {
                returned = true;
                continue;
            }
            let param = Token::new(TableId::Param, id);
            if p.sequence as usize != next
                || p.flags != 0
                || self.has_attribute(param, "System.ParamArrayAttribute")?
                || self.has_attribute(
                    param,
                    "System.Runtime.CompilerServices.ParamCollectionAttribute",
                )?
                || self.has_attribute(param, "System.Runtime.InteropServices.OptionalAttribute")?
            {
                return Ok(false);
            }
            next += 1;
        }
        Ok(next - 1 == count)
    }

    // An extension needs the first signature. An instance surface must be
    // nonempty and contain only distinct, supported signatures.
    fn methods(
        &self,
        owner: Token,
        name: &str,
        extension: bool,
        signatures: &[Vec<u8>],
    ) -> Result<bool> {
        let t = self.metadata.tables();
        let mut seen = HashSet::new();
        for id in t.method_range(Rid::new(owner.rid()))? {
            let m = t.method_def(id)?;
            if self.metadata.strings().str(m.name)? != name || (m.flags & 7) != 6 {
                continue;
            }
            let raw = self.metadata.blobs().get(m.signature)?;
            let Some(index) = signatures.iter().position(|s| policy::same_bytes(s, raw)) else {
                return Ok(false);
            };
            let method = Token::new(TableId::MethodDef, id);
            let (arity, count) = match (extension, raw) {
                (true, [0x10, arity, count, ..]) => (*arity, *count),
                (false, [0x20, count, ..]) => (0, *count),
                _ => return Ok(false),
            };
            self.generics(method, arity as usize, false)?;
            let ordinary = self.ordinary_params(id, count as usize)?;
            if !seen.insert(index)
                || !policy::callable_member(
                    m.flags,
                    extension,
                    self.extension_attribute(method)?,
                    ordinary,
                )
            {
                return Ok(false);
            }
        }
        Ok(policy::overload_set(
            extension,
            seen.len(),
            seen.contains(&0),
        ))
    }

    fn starts_with(&self, owner: Token, comparison: Token) -> Result<bool> {
        let culture =
            self.definition_id("System.Globalization.CultureInfo", Some("System.Object"), 0)?;
        let allowed = [
            [vec![0x20, 2, BOOL, STRING], typed(VALUE, comparison)].concat(),
            vec![0x20, 1, BOOL, STRING],
            vec![0x20, 1, BOOL, CHAR],
            [vec![0x20, 3, BOOL, STRING, BOOL], typed(CLASS, culture)].concat(),
        ];
        self.methods(owner, "StartsWith", false, &allowed)
    }

    fn ordinal_field(&self, owner: Token) -> Result<bool> {
        if self.ordinal_method_conflict(owner)? {
            return Ok(false);
        }
        let t = self.metadata.tables();
        let mut found = false;
        for id in t.field_range(Rid::new(owner.rid()))? {
            let f = t.field(id)?;
            if self.metadata.strings().str(f.name)? != "Ordinal" {
                continue;
            }
            let field = Token::new(TableId::Field, id);
            let constants = t.rows_for_parent(TableId::Constant, field)?;
            let [rid] = constants.as_slice() else {
                return Ok(false);
            };
            let value = t.constant(*rid)?;
            if found
                || f.flags != 0x8056
                || value.type_raw != I4 as u16
                || self.metadata.blobs().get(value.value)? != 4i32.to_le_bytes()
                || self.metadata.blobs().get(f.signature)?
                    != [vec![6], typed(VALUE, owner)].concat()
            {
                return Ok(false);
            }
            found = true;
        }
        Ok(found)
    }

    // The consumer reads Ordinal as a value from an unrelated type. A public
    // method on this owner can turn that lookup into a method group before
    // overload resolution, even when its parameters would not match a call.
    fn ordinal_method_conflict(&self, owner: Token) -> Result<bool> {
        let t = self.metadata.tables();
        for id in t.method_range(Rid::new(owner.rid()))? {
            let method = t.method_def(id)?;
            let name = self.metadata.strings().str(method.name)?;
            if policy::ordinal_method_conflict(method.flags, name.as_bytes()) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn ordinal_property(&self, owner: Token) -> Result<bool> {
        if self.ordinal_method_conflict(owner)? {
            return Ok(false);
        }
        let t = self.metadata.tables();
        let maps = t.rows_with_key(TableId::PropertyMap, owner.rid())?;
        let [map] = maps.as_slice() else {
            return Ok(false);
        };
        let mut found = false;
        let class = typed(CLASS, owner);
        for id in t.property_range(Rid::new(*map))? {
            let property = t.property(id)?;
            if self.metadata.strings().str(property.name)? != "Ordinal" {
                continue;
            }
            let semantics = t.semantics_for(Token::new(TableId::Property, id))?;
            let [rid] = semantics.as_slice() else {
                return Ok(false);
            };
            let getter = t.method_semantics(*rid)?;
            let method = t.method_def(getter.method.get())?;
            self.generics(getter.method.token(), 0, false)?;
            if found
                || getter.semantics != 2
                || t.type_of_method(getter.method)?.map(|r| r.token()) != Some(owner)
                || self.metadata.strings().str(method.name)? != "get_Ordinal"
                || method.flags & 0x0817 != 0x0816
                || self.metadata.blobs().get(property.type_signature)?
                    != [&[8, 0][..], &class].concat()
                || self.metadata.blobs().get(method.signature)? != [&[0, 0][..], &class].concat()
            {
                return Ok(false);
            }
            found = true;
        }
        Ok(found)
    }

    fn extension_owner(&self, name: &str) -> Result<Token> {
        let owner = self.definition_id(name, Some("System.Object"), 0)?;
        let d = self.metadata.tables().type_def(owner.rid())?;
        if d.flags & 0x180 != 0x180 || !self.extension_attribute(owner)? {
            return Err(format!("Invalid extension class {name}.").into());
        }
        Ok(owner)
    }

    fn select(&self, receiver: &[u8], indexed: bool) -> Result<Vec<u8>> {
        let result = constructed(CLASS, self.token(SEQUENCE)?, &[RESULT]);
        let selector = if indexed {
            constructed(
                CLASS,
                self.token("System.Func`3")?,
                &[SOURCE, &[I4], RESULT],
            )
        } else {
            constructed(CLASS, self.token("System.Func`2")?, &[SOURCE, RESULT])
        };
        Ok(generic(2, &result, &[receiver, &selector]))
    }

    fn linq(&self, f: &mut ExtensionFacts) -> Result<()> {
        let owner = self.extension_owner("System.Linq.Enumerable")?;
        let source = constructed(CLASS, self.token(SEQUENCE)?, &[SOURCE]);
        let result = constructed(CLASS, self.token(SET)?, &[SOURCE]);
        let comparer = constructed(CLASS, self.token(EQUALITY)?, &[SOURCE]);
        f.enumerable_select = self.methods(
            owner,
            "Select",
            true,
            &[self.select(&source, false)?, self.select(&source, true)?],
        )?;
        f.to_hash_set = self.methods(
            owner,
            "ToHashSet",
            true,
            &[
                generic(1, &result, &[&source, &comparer]),
                generic(1, &result, &[&source]),
            ],
        )?;
        Ok(())
    }

    fn immutable(&self, f: &mut ExtensionFacts) -> Result<()> {
        let array = self.definition_id(ARRAY, Some("System.ValueType"), 1)?;
        f.immutable_enumerable = self.conversion(array, SEQUENCE, TYPE_ARG)?;
        let owner = self.extension_owner("System.Linq.ImmutableArrayExtensions")?;
        let result = constructed(VALUE, array, &[SOURCE]);
        f.immutable_select =
            self.methods(owner, "Select", true, &[self.select(&result, false)?])?;
        let factory = self.extension_owner("System.Collections.Immutable.ImmutableArray")?;
        let mut signatures = vec![];
        for (kind, name) in [
            (CLASS, SEQUENCE),
            (VALUE, "System.Span`1"),
            (VALUE, "System.ReadOnlySpan`1"),
        ] {
            let source = constructed(kind, self.token(name)?, &[SOURCE]);
            signatures.push(generic(1, &result, &[&source]));
        }
        let t = self.metadata.tables();
        for id in t.nested_types(Rid::new(array.rid()))? {
            let d = t.type_def(id)?;
            if self.metadata.strings().str(d.type_name)? == "Builder" && d.flags & 7 == 2 {
                let builder = Token::new(TableId::TypeDef, id);
                self.generics(builder, 1, false)?;
                let source = constructed(CLASS, builder, &[SOURCE]);
                signatures.push(generic(1, &result, &[&source]));
            }
        }
        f.to_immutable_array = self.methods(factory, "ToImmutableArray", true, &signatures)?;
        Ok(())
    }
}

// ECMA-335 II.23.2. Encode just the required signature grammar, using the
// image's own TypeDefOrRef tokens. Whole-blob equality excludes extra modifiers,
// sentinel parameters, trailing bytes and substituted generic arguments.
const BOOL: u8 = 0x02;
const CHAR: u8 = 0x03;
const I4: u8 = 0x08;
const STRING: u8 = 0x0e;
const VALUE: u8 = 0x11;
const CLASS: u8 = 0x12;
const TYPE_ARG: &[u8] = &[0x13, 0];
const SOURCE: &[u8] = &[0x1e, 0];
const RESULT: &[u8] = &[0x1e, 1];

fn typed(kind: u8, token: Token) -> Vec<u8> {
    let coded = (token.rid() << 2) | u32::from(token.table() == Some(TableId::TypeRef));
    let mut buf = [0; 4];
    // A 24-bit RID plus the two tag bits fits in a 29-bit compressed integer.
    let n = compressed::write_u32(coded, &mut buf).expect("bounded TypeDefOrRef");
    let mut bytes = vec![kind];
    bytes.extend_from_slice(&buf[..n]);
    bytes
}

fn constructed(kind: u8, definition: Token, args: &[&[u8]]) -> Vec<u8> {
    let mut bytes = vec![0x15];
    bytes.extend(typed(kind, definition));
    bytes.push(args.len() as u8);
    for arg in args {
        bytes.extend_from_slice(arg);
    }
    bytes
}

fn generic(arity: u8, result: &[u8], params: &[&[u8]]) -> Vec<u8> {
    let mut bytes = vec![0x10, arity, params.len() as u8];
    bytes.extend_from_slice(result);
    for p in params {
        bytes.extend_from_slice(p);
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversions_preserve_the_declaring_type_argument() {
        let target = Token::new(TableId::TypeRef, 17);
        let required = constructed(CLASS, target, &[TYPE_ARG]);
        assert_eq!(required, [0x15, 0x12, 0x45, 1, 0x13, 0]);
        assert!(policy::direct_conversion(false, &required, &required));
        assert!(!policy::direct_conversion(true, &required, &required));
        for other in [
            constructed(CLASS, target, &[SOURCE]),
            constructed(CLASS, target, &[&[STRING]]),
            constructed(CLASS, target, &[&[0x13, 1]]),
            constructed(CLASS, Token::new(TableId::TypeDef, 17), &[TYPE_ARG]),
            constructed(VALUE, target, &[TYPE_ARG]),
        ] {
            assert!(!policy::direct_conversion(false, &other, &required));
        }
    }

    #[test]
    fn selector_uses_both_method_parameters_in_order() {
        let sequence = Token::new(TableId::TypeRef, 17);
        let source = constructed(CLASS, sequence, &[SOURCE]);
        let result = constructed(CLASS, sequence, &[RESULT]);
        let func = constructed(CLASS, Token::new(TableId::TypeRef, 32), &[SOURCE, RESULT]);
        let bytes = generic(2, &result, &[&source, &func]);
        let parsed = cildec::MethodSig::parse(&bytes).unwrap();
        assert_eq!(parsed.calling_convention, cildec::CallConv::Generic(2));
        let cildec::Type::GenericInst { def, args, .. } = &parsed.params[1].type_ else {
            panic!()
        };
        assert_eq!(*def, Token::new(TableId::TypeRef, 32));
        assert_eq!(args, &[cildec::Type::MVar(0), cildec::Type::MVar(1)]);
        let cildec::Type::GenericInst { def, args, .. } = &parsed.return_type.type_ else {
            panic!()
        };
        assert_eq!(*def, sequence);
        assert_eq!(args, &[cildec::Type::MVar(1)]);
        assert!(!policy::same_bytes(
            &bytes,
            &generic(2, &source, &[&source, &func])
        ));
    }

    // A bare metadata image with a single public method and one parameter.
    // The reader must check both the signature and its associated rows.
    fn member(signature: &[u8], flags: u16, parameter: u16) -> Vec<u8> {
        let mut bytes = vec![0u8; 256];
        bytes[0..4].copy_from_slice(b"BSJB");
        bytes[12] = 4;
        bytes[22] = 3;
        let mut at = 24;
        for (offset, size, name) in [
            (80, 96, b"#~".as_slice()),
            (176, 48, b"#Strings"),
            (224, 32, b"#Blob"),
        ] {
            bytes[at] = offset;
            bytes[at + 4] = size;
            bytes[at + 8..at + 8 + name.len()].copy_from_slice(name);
            at += 8 + (name.len() + 1).next_multiple_of(4);
        }
        bytes[84] = 2;
        bytes[87] = 1;
        bytes[88] = 0x44; // TypeDef, MethodDef
        bytes[89] = 1; // Param
        at = 104;
        for value in [
            1u16, 0, 1, 0, 1, 0, 1, 0, 1, 0, 0, 1, 1, 0, 0, 0, flags, 3, 1, 1, parameter, 1, 0,
        ] {
            bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
            at += 2;
        }
        bytes[176..190].copy_from_slice(b"\0T\0StartsWith\0");
        bytes[225] = signature.len() as u8;
        bytes[226..226 + signature.len()].copy_from_slice(signature);
        bytes
    }

    #[test]
    fn ordinary_surface_allows_a_subset_but_rejects_other_signatures_and_optional_args() {
        let check = |signature: &[u8], flags, parameter| {
            let bytes = member(signature, flags, parameter);
            let md = Metadata::parse(&bytes).unwrap();
            let owner = Token::new(TableId::TypeDef, 1);
            let mut image = Image {
                metadata: &md,
                owner: CORE,
                framework: &[],
                symbols: HashMap::new(),
                ambiguous: false,
            };
            image.definition(EXTENSION, 2);
            image
                .methods(
                    owner,
                    "StartsWith",
                    false,
                    &[vec![0x20, 1, BOOL, STRING], vec![0x20, 1, BOOL, CHAR]],
                )
                .unwrap()
        };
        let ordinary = [0x20, 1, BOOL, CHAR];
        assert!(check(&ordinary, 6, 0));
        assert!(!check(&[0x20, 1, BOOL, 0x1c], 6, 0));
        assert!(!check(&ordinary, 0x16, 0));
        assert!(!check(&ordinary, 6, 0x10));
        assert!(!check(&ordinary, 1, 0));
        assert!(check(&ordinary, 6, 0));
    }

    #[test]
    fn ordinal_member_access_rejects_public_method_groups_on_the_owner() {
        let conflict = |name: &str, flags| {
            let mut bytes = member(&[0x20, 1, BOOL, CHAR], flags, 0);
            let start = 179; // Name of the fixture's sole MethodDef.
            bytes[start..start + name.len()].copy_from_slice(name.as_bytes());
            bytes[start + name.len()] = 0;
            let md = Metadata::parse(&bytes).unwrap();
            let image = Image {
                metadata: &md,
                owner: CORE,
                framework: &[],
                symbols: HashMap::new(),
                ambiguous: false,
            };
            image
                .ordinal_method_conflict(Token::new(TableId::TypeDef, 1))
                .unwrap()
        };
        assert!(!conflict("Create", 0x96));
        assert!(conflict("Ordinal", 0x96)); // public static
        assert!(conflict("Ordinal", 0x86)); // public instance
        for access in 0..6 {
            assert!(!conflict("Ordinal", 0x90 | access));
        }
        assert!(!conflict("ordinal", 0x96));
        assert!(!conflict("Create", 0x96));
    }

    #[test]
    fn every_relation_and_both_facades_are_required() {
        let mut rows = [true; 9];
        for i in 0..rows.len() {
            rows[i] = false;
            assert!(!policy::complete_extensions(true, true, &rows));
            rows[i] = true;
        }
        assert!(!policy::complete_extensions(false, true, &rows));
        assert!(!policy::complete_extensions(true, false, &rows));
        assert!(!policy::complete_extensions(true, true, &rows[..8]));
        assert!(policy::complete_extensions(true, true, &rows));
        assert!(!policy::overload_set(true, 1, false));
        assert!(policy::overload_set(true, 2, true));
        assert!(policy::callable_member(0x96, true, true, true));
        assert!(!policy::callable_member(0x96, true, false, true));
        assert!(!policy::callable_member(0x86, true, true, true));
        assert!(!policy::callable_member(0x96, true, true, false));
    }
}

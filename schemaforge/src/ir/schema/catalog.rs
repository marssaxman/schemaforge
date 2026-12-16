//! Declaration and type rules shared by the schema, logical, and plan IRs.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use crate::ir::ast::{Name, Spanned};

use super::{
    Binding, DeclId, Diagnostic, Field, FieldId, Literal, Type, Unique,
};

type Span = Option<Range<usize>>;

#[derive(Clone, Copy)]
pub(crate) enum DataKind<'a> {
    Record(&'a [Spanned<Field>]),
    Enum(&'a [Name]),
    Specialization(&'a Spanned<Type>),
    Opaque,
    Table(&'a [Spanned<Field>]),
    Query(&'a [Spanned<Binding>], &'a Spanned<Type>),
    Proc(&'a [Spanned<Binding>]),
}

pub(crate) struct Entry<'a> {
    pub id: DeclId,
    pub name: &'a Name,
    pub kind: DataKind<'a>,
}

pub(crate) struct Catalog<'a> {
    declarations: HashMap<DeclId, Entry<'a>>,
}

impl<'a> Catalog<'a> {
    pub fn new(
        entries: impl IntoIterator<Item = Entry<'a>>,
    ) -> Result<Self, Diagnostic> {
        let mut declarations = HashMap::new();
        let mut names = HashSet::new();
        let mut order = Vec::new();
        for entry in entries {
            let id = entry.id;
            let name = entry.name;
            if declarations.insert(id, entry).is_some()
                || !names.insert(&name.value)
            {
                return Err(Diagnostic::new(
                    "duplicate declaration ID or name",
                    &name.span,
                ));
            }
            order.push(id);
        }

        let catalog = Self { declarations };
        for &id in &order {
            let entry = &catalog.declarations[&id];
            if let DataKind::Specialization(base) = entry.kind {
                catalog.valid_type(&base.value, &base.span)?;
            }
            catalog.check_fields(entry)?;
        }
        let mut visited = HashSet::new();
        let mut active = HashSet::new();
        for id in order {
            let entry = &catalog.declarations[&id];
            catalog.check_containment(
                id,
                &entry.name.span,
                &mut visited,
                &mut active,
            )?;
        }
        Ok(catalog)
    }

    fn check_fields(&self, entry: &Entry) -> Result<(), Diagnostic> {
        if let DataKind::Enum(members) = entry.kind {
            if members.is_empty() {
                return Err(Diagnostic::new(
                    "an enum needs a member",
                    &entry.name.span,
                ));
            }
            let mut names = HashMap::new();
            for member in members {
                if let Some(previous) =
                    names.insert(&member.value, &member.span)
                {
                    return Err(Diagnostic::new(
                        "duplicate enum member",
                        &member.span,
                    )
                    .with_related(previous));
                }
            }
        }
        let (DataKind::Record(fields) | DataKind::Table(fields)) = entry.kind
        else {
            return Ok(());
        };
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        let mut identity = false;
        for field in fields {
            let field = &field.value;
            if !ids.insert(field.id) || !names.insert(&field.name.value) {
                return Err(Diagnostic::new(
                    "duplicate field ID or name",
                    &field.name.span,
                ));
            }
            if field.identity {
                if !matches!(entry.kind, DataKind::Table(_))
                    || identity
                    || field.ty.value != Type::Ref(entry.id)
                {
                    return Err(Diagnostic::new(
                        "invalid identity field",
                        &field.name.span,
                    ));
                }
                identity = true;
            }
            self.valid_type(&field.ty.value, &field.ty.span)?;
        }
        Ok(())
    }

    pub fn valid_type(&self, ty: &Type, span: &Span) -> Result<(), Diagnostic> {
        match ty {
            Type::Scalar(_) => {}
            Type::Named(id) => {
                let decl = self.lookup(*id, span)?;
                if !matches!(
                    decl.kind,
                    DataKind::Record(_)
                        | DataKind::Enum(_)
                        | DataKind::Specialization(_)
                ) {
                    return Err(Diagnostic::new(
                        format!(
                            "{} is not a named value type",
                            decl.name.value
                        ),
                        span,
                    )
                    .with_related(&decl.name.span));
                }
            }
            Type::Opaque(id) => {
                let decl = self.lookup(*id, span)?;
                if !matches!(decl.kind, DataKind::Opaque) {
                    return Err(Diagnostic::new(
                        format!("{} is not an opaque type", decl.name.value),
                        span,
                    )
                    .with_related(&decl.name.span));
                }
            }
            Type::Row(id) => {
                self.table(*id, span)?;
            }
            Type::Ref(id) => {
                let fields = self.table(*id, span)?;
                if !fields.iter().any(|field| field.value.identity) {
                    return Err(Diagnostic::new(
                        "reference target requires a table identity",
                        span,
                    ));
                }
            }
            Type::Seq(element) | Type::Optional(element) => {
                self.valid_type(element, span)?
            }
        }
        Ok(())
    }

    fn check_containment(
        &self,
        id: DeclId,
        span: &Span,
        visited: &mut HashSet<DeclId>,
        active: &mut HashSet<DeclId>,
    ) -> Result<(), Diagnostic> {
        if visited.contains(&id) {
            return Ok(());
        }
        if !active.insert(id) {
            return Err(Diagnostic::new("cyclic value type definition", span));
        }
        match self.lookup(id, span)?.kind {
            DataKind::Record(fields) | DataKind::Table(fields) => {
                for field in fields {
                    self.check_type_containment(
                        &field.value.ty,
                        visited,
                        active,
                    )?;
                }
            }
            DataKind::Specialization(base) => {
                self.check_type_containment(base, visited, active)?;
            }
            _ => {}
        }
        active.remove(&id);
        visited.insert(id);
        Ok(())
    }

    fn check_type_containment(
        &self,
        ty: &Spanned<Type>,
        visited: &mut HashSet<DeclId>,
        active: &mut HashSet<DeclId>,
    ) -> Result<(), Diagnostic> {
        let mut nested = &ty.value;
        while let Type::Seq(element) | Type::Optional(element) = nested {
            nested = element;
        }
        if let Type::Named(id) | Type::Row(id) = *nested {
            self.check_containment(id, &ty.span, visited, active)?;
        }
        Ok(())
    }

    /// Follow defining types at the outer level, retaining the declared types
    /// of elements and fields. The catalog has already checked for cycles.
    pub fn underlying_type<'ty>(
        &'ty self,
        mut ty: &'ty Type,
        span: &Span,
    ) -> Result<&'ty Type, Diagnostic> {
        while let Type::Named(id) = *ty {
            let DataKind::Specialization(base) = self.lookup(id, span)?.kind
            else {
                break;
            };
            ty = &base.value;
        }
        Ok(ty)
    }

    pub fn specialization_base(
        &self,
        target: &Spanned<DeclId>,
    ) -> Result<&'a Type, Diagnostic> {
        let entry = self.lookup(target.value, &target.span)?;
        match entry.kind {
            DataKind::Specialization(base) => Ok(&base.value),
            _ => Err(Diagnostic::new(
                "expected a named type specialization",
                &target.span,
            )
            .with_related(&entry.name.span)),
        }
    }

    pub fn optional_element<'ty>(
        &'ty self,
        ty: &'ty Type,
        span: &Span,
    ) -> Result<Option<&'ty Type>, Diagnostic> {
        match self.underlying_type(ty, span)? {
            Type::Optional(element) => Ok(Some(element)),
            _ => Ok(None),
        }
    }

    pub fn check_literal(
        &self,
        literal: &Literal,
        ty: &Type,
        span: &Span,
    ) -> Result<(), Diagnostic> {
        if literal.fits_type(self.underlying_type(ty, span)?) {
            Ok(())
        } else {
            Err(Diagnostic::new("literal does not fit its type", span))
        }
    }

    fn lookup(
        &self,
        id: DeclId,
        span: &Span,
    ) -> Result<&Entry<'a>, Diagnostic> {
        self.declarations.get(&id).ok_or_else(|| {
            Diagnostic::new(format!("unknown declaration ID {}", id.0), span)
        })
    }

    pub fn table(
        &self,
        id: DeclId,
        span: &Span,
    ) -> Result<&'a [Spanned<Field>], Diagnostic> {
        let decl = self.lookup(id, span)?;
        match decl.kind {
            DataKind::Table(fields) => Ok(fields),
            _ => Err(Diagnostic::new(
                format!("{} is not a table", decl.name.value),
                span,
            )
            .with_related(&decl.name.span)),
        }
    }

    pub fn record(
        &self,
        id: DeclId,
        span: &Span,
    ) -> Result<&'a [Spanned<Field>], Diagnostic> {
        let decl = self.lookup(id, span)?;
        match decl.kind {
            DataKind::Record(fields) => Ok(fields),
            _ => Err(Diagnostic::new(
                format!("{} is not a record type", decl.name.value),
                span,
            )
            .with_related(&decl.name.span)),
        }
    }

    pub fn field_owner(
        &self,
        ty: &Type,
        span: &Span,
    ) -> Result<(&'a Name, &'a [Spanned<Field>]), Diagnostic> {
        let (owner, fields) = match *ty {
            Type::Named(id) => (id, self.record(id, span)?),
            Type::Row(id) | Type::Ref(id) => (id, self.table(id, span)?),
            _ => {
                return Err(Diagnostic::new(
                    "field access requires a record, row or reference",
                    span,
                ));
            }
        };
        Ok((self.lookup(owner, span)?.name, fields))
    }

    pub fn enum_member(
        &self,
        id: &Spanned<DeclId>,
        member: &Name,
    ) -> Result<Type, Diagnostic> {
        let entry = self.lookup(id.value, &id.span)?;
        let DataKind::Enum(members) = entry.kind else {
            return Err(Diagnostic::new("expected an enum type", &id.span));
        };
        if !members.iter().any(|name| name.value == member.value) {
            return Err(Diagnostic::new(
                format!(
                    "unknown member {} on {}",
                    member.value, entry.name.value
                ),
                &member.span,
            )
            .with_related(&entry.name.span));
        }
        Ok(Type::Named(id.value))
    }

    pub fn procedure(
        &self,
        id: &Spanned<DeclId>,
        arguments: usize,
    ) -> Result<&'a [Spanned<Binding>], Diagnostic> {
        let entry = self.lookup(id.value, &id.span)?;
        let DataKind::Proc(parameters) = entry.kind else {
            return Err(Diagnostic::new("expected a procedure", &id.span)
                .with_related(&entry.name.span));
        };
        if arguments != parameters.len() {
            return Err(Diagnostic::new(
                format!(
                    "expected {} procedure arguments, found {arguments}",
                    parameters.len()
                ),
                &id.span,
            )
            .with_related(&entry.name.span));
        }
        Ok(parameters)
    }

    pub fn query(
        &self,
        id: &Spanned<DeclId>,
        arguments: usize,
    ) -> Result<(&'a [Spanned<Binding>], &'a Spanned<Type>), Diagnostic> {
        let entry = self.lookup(id.value, &id.span)?;
        let DataKind::Query(parameters, result) = entry.kind else {
            return Err(Diagnostic::new("expected a query", &id.span)
                .with_related(&entry.name.span));
        };
        if arguments != parameters.len() {
            return Err(Diagnostic::new(
                format!(
                    "expected {} query arguments, found {arguments}",
                    parameters.len()
                ),
                &id.span,
            )
            .with_related(&entry.name.span));
        }
        Ok((parameters, result))
    }

    pub fn equality_type(
        &self,
        ty: &Type,
        span: &Span,
    ) -> Result<(), Diagnostic> {
        match self.underlying_type(ty, span)? {
            Type::Row(_) => {
                Err(Diagnostic::new("table rows do not support equality", span))
            }
            Type::Opaque(_) => Err(Diagnostic::new(
                "opaque values do not support equality",
                span,
            )),
            Type::Named(id) => {
                if matches!(self.lookup(*id, span)?.kind, DataKind::Enum(_)) {
                    return Ok(());
                }
                for field in self.record(*id, span)? {
                    self.equality_type(&field.value.ty.value, span)?;
                }
                Ok(())
            }
            Type::Optional(inner) | Type::Seq(inner) => {
                self.equality_type(inner, span)
            }
            Type::Ref(_) | Type::Scalar(_) => Ok(()),
        }
    }

    pub fn limit_type(&self, ty: &Type, span: &Span) -> Result<(), Diagnostic> {
        if matches!(ty, Type::Scalar(scalar) if scalar.integer_range().is_some())
        {
            Ok(())
        } else {
            Err(Diagnostic::new("limit requires an integer", span))
        }
    }

    pub fn ordering_type(
        &self,
        ty: &Type,
        span: &Span,
    ) -> Result<(), Diagnostic> {
        use super::Scalar;
        if matches!(ty, Type::Scalar(scalar) if *scalar == Scalar::Text || scalar.integer_range().is_some())
        {
            Ok(())
        } else {
            Err(Diagnostic::new("ordering requires integers or text", span))
        }
    }

    pub fn sequence_binding(
        &self,
        ty: &Type,
        span: &Span,
        binding: Option<&Spanned<Binding>>,
    ) -> Result<(), Diagnostic> {
        let element = self.sequence_element(ty, span)?;
        if let Some(binding) = binding {
            self.expect_type(element, &binding.value.ty.value, &binding.span)?;
        }
        Ok(())
    }

    pub fn sequence_element<'ty>(
        &self,
        ty: &'ty Type,
        span: &Span,
    ) -> Result<&'ty Type, Diagnostic> {
        match ty {
            Type::Seq(element) => Ok(element),
            _ => Err(Diagnostic::new("expected a sequence", span)),
        }
    }

    pub fn check_unique(
        &self,
        fields: &[Spanned<Field>],
        clauses: &[Unique<FieldId>],
    ) -> Result<(), Diagnostic> {
        for clause in clauses {
            if clause.value.is_empty() {
                return Err(Diagnostic::new(
                    "a unique constraint needs a field",
                    &clause.span,
                ));
            }
            for id in &clause.value {
                let field = find_field(fields, id)?;
                if field.identity {
                    return Err(Diagnostic::new(
                        "a unique constraint requires a data field",
                        &id.span,
                    ));
                }
                self.equality_type(&field.ty.value, &id.span)?;
            }
        }
        Ok(())
    }

    pub fn expect_type(
        &self,
        expected: &Type,
        actual: &Type,
        span: &Span,
    ) -> Result<(), Diagnostic> {
        if expected == actual {
            return Ok(());
        }
        Err(Diagnostic::new(
            format!(
                "expected type {}, found {}",
                self.type_name(expected),
                self.type_name(actual)
            ),
            span,
        ))
    }

    fn type_name(&self, ty: &Type) -> String {
        let name = |id| {
            self.declarations.get(&id).map_or_else(
                || format!("#{}", id.0),
                |decl| decl.name.value.clone(),
            )
        };
        match ty {
            Type::Scalar(scalar) => scalar.name().into(),
            Type::Named(id) | Type::Opaque(id) | Type::Row(id) => name(*id),
            Type::Ref(id) => format!("ref<{}>", name(*id)),
            Type::Seq(inner) => format!("seq<{}>", self.type_name(inner)),
            Type::Optional(inner) => {
                format!("optional<{}>", self.type_name(inner))
            }
        }
    }
}

pub(crate) fn find_field<'a>(
    fields: &'a [Spanned<Field>],
    field: &Spanned<FieldId>,
) -> Result<&'a Field, Diagnostic> {
    fields
        .iter()
        .find(|decl| decl.value.id == field.value)
        .map(|decl| &decl.value)
        .ok_or_else(|| {
            Diagnostic::new(
                format!("unknown field ID {}", field.value.0),
                &field.span,
            )
        })
}

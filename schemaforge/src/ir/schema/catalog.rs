//! Declaration and type rules shared by the schema and logical boundaries.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use crate::ir::ast::{Name, Spanned};

use super::{DeclId, Diagnostic, Field, FieldId, Type};

type Span = Option<Range<usize>>;

#[derive(Clone, Copy)]
pub(in crate::ir) enum DataKind<'a> {
    Record(&'a [Spanned<Field>]),
    Table(&'a [Spanned<Field>]),
    Operation,
}

pub(in crate::ir) struct Entry<'a> {
    pub id: DeclId,
    pub name: &'a Name,
    pub kind: DataKind<'a>,
}

pub(in crate::ir) struct Catalog<'a> {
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
            catalog.check_fields(&catalog.declarations[&id])?;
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
                self.record(*id, span)?;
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
            Type::Seq(element) => self.valid_type(element, span)?,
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
        if let DataKind::Record(fields) | DataKind::Table(fields) =
            self.lookup(id, span)?.kind
        {
            for field in fields {
                let mut ty = &field.value.ty.value;
                while let Type::Seq(element) = ty {
                    ty = element;
                }
                if let Type::Named(next) | Type::Row(next) = ty {
                    self.check_containment(
                        *next,
                        &field.value.ty.span,
                        visited,
                        active,
                    )?;
                }
            }
        }
        active.remove(&id);
        visited.insert(id);
        Ok(())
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
            Type::Named(id) | Type::Row(id) => name(*id),
            Type::Ref(id) => format!("ref<{}>", name(*id)),
            Type::Seq(inner) => format!("seq<{}>", self.type_name(inner)),
        }
    }
}

pub(in crate::ir) fn find_field<'a>(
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

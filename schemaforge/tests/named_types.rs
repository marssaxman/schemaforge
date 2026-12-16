use std::path::Path;

use schemaforge::backend::rust;
use schemaforge::frontend::parse_ast_for_path;
use schemaforge::ir::schema::{DeclId, Scalar, Type};
use schemaforge::ir::{ast, logical, plan, schema};
use schemaforge::passes::resolve_schema;
use schemaforge::registry::find_pass;
use schemaforge::Error;

#[test]
fn named_definitions_and_exact_types_survive_the_public_passes() {
    let source = r#"dialect 1;
schema named_types;
type Forward = MaybeKey;
type MaybeKey = optional<Key>;
type Key = u64;
type History = seq<Forward>;
type EntryValue = Entry;
type Owner = ref<Entry>;
type StateCopy = State;
type SnapshotCopy = Snapshot;
type PayloadCopy = Payload;
type State = enum(Ready, Busy);
type Snapshot = { key: Forward };
opaque Payload;
table Entry { identity id, key: Forward, previous: optional<Owner>, unique (key) }
query keep(input: Forward) -> Forward { input }
"#;
    let ast = parse(source);
    let schema_kdl = run_pass("resolve-schema", &ast::print_kdl(&ast));
    let logical_kdl = run_pass("lower-logical", &schema_kdl);
    let plan_kdl = run_pass("plan-scan", &logical_kdl);
    let schema = schema::parse_kdl(&schema_kdl).unwrap();
    let logical = logical::parse_kdl(&logical_kdl).unwrap();
    let plan = plan::parse_kdl(&plan_kdl).unwrap();
    assert_eq!(schema::print_kdl(&schema), schema_kdl);
    assert_eq!(logical::print_kdl(&logical), logical_kdl);
    assert_eq!(plan::print_kdl(&plan), plan_kdl);

    let definitions = [
        ("MaybeKey", Type::Named(DeclId(1))),
        (
            "optional<Key>",
            Type::Optional(Box::new(Type::Named(DeclId(2)))),
        ),
        ("u64", Type::Scalar(Scalar::U64)),
        ("seq<Forward>", Type::Seq(Box::new(Type::Named(DeclId(0))))),
        ("Entry", Type::Row(DeclId(12))),
        ("ref<Entry>", Type::Ref(DeclId(12))),
        ("State", Type::Named(DeclId(9))),
        ("Snapshot", Type::Named(DeclId(10))),
        ("Payload", Type::Opaque(DeclId(11))),
    ];
    for (index, (text, expected)) in definitions.iter().enumerate() {
        let schema = &schema.declarations[index];
        let logical = &logical.declarations[index];
        let plan = &plan.declarations[index];
        let (
            schema::DeclKind::Specialization(schema_base),
            logical::DeclKind::Specialization(logical_base),
            plan::DeclKind::Specialization(plan_base),
        ) = (&schema.value.kind, &logical.value.kind, &plan.value.kind)
        else {
            panic!("expected a specialization with defining type {text}");
        };
        assert_eq!(schema.value.id, DeclId(index as u32));
        assert_eq!(logical.value.id, schema.value.id);
        assert_eq!(plan.value.id, schema.value.id);
        assert_eq!(logical.value.name, schema.value.name);
        assert_eq!(plan.value.name, schema.value.name);
        assert_eq!(&schema_base.value, expected);
        assert_eq!(&source[schema_base.span.clone().unwrap()], *text);
        assert_eq!(logical_base, schema_base);
        assert_eq!(plan_base, schema_base);
    }

    let plan::DeclKind::Query {
        parameters,
        result,
        body,
    } = &plan.declarations.last().unwrap().value.kind
    else {
        panic!("expected the keep query");
    };
    let forward = Type::Named(DeclId(0));
    assert_eq!(parameters[0].value.ty.value, forward);
    assert_eq!(result.value, forward);
    assert_eq!(body.value.ty, forward);

    let error = rust::emit(&plan).unwrap_err();
    assert_eq!(
        error.message,
        "Rust generation does not yet support named type specializations"
    );
    assert_eq!(&source[error.span.unwrap()], "MaybeKey");
}

#[test]
fn independently_named_types_remain_distinct() {
    let ast = parse(
        "dialect 1; schema named_types; type Distance = u64; type Duration = u64;\n\
         query convert(input: Duration) -> Distance { input }",
    );
    let error = resolve_schema::run(&ast).unwrap_err();
    assert_eq!(error.message, "expected type Distance, found Duration");
}

#[test]
fn rejects_unused_value_cycles_with_the_closing_type_span() {
    for (declarations, closing_type) in [
        ("type A = A;", "A"),
        ("type A = B; type B = A;", "A"),
        ("type A = optional<seq<A>>;", "optional<seq<A>>"),
        (
            "type A = R; type R = { field: optional<A> };",
            "optional<A>",
        ),
        ("type A = R; table R { field: optional<A> }", "optional<A>"),
    ] {
        let source = format!("dialect 1; schema named_types; {declarations}");
        let error = resolve_schema::run(&parse(&source)).unwrap_err();
        let start = source.rfind(closing_type).unwrap();
        assert_eq!(
            error.message, "cyclic value type definition",
            "{declarations}"
        );
        assert_eq!(error.span, Some(start..start + closing_type.len()));
    }
}

#[test]
fn decoded_specializations_validate_defining_types_at_every_boundary() {
    for (definition, message) in [
        (r#"named 99 span="25..29""#, "unknown declaration ID 99"),
        (r#"named 32 span="25..29""#, "cyclic value type definition"),
    ] {
        let declarations = format!(
            r#"{{
                name "named_types"
                specialization 31 {{ name "Forward"; named 32; }}
                specialization 32 {{ name "Base"; {definition}; }}
            }}"#,
        );
        let Err(Error::Schema(schema)) =
            schema::parse_kdl(&format!("schema {declarations}"))
        else {
            panic!("expected a schema diagnostic for {definition}");
        };
        let Err(Error::Logical(logical)) =
            logical::parse_kdl(&format!("logical {declarations}"))
        else {
            panic!("expected a logical diagnostic for {definition}");
        };
        let Err(Error::Plan(plan)) =
            plan::parse_kdl(&format!("plan {declarations}"))
        else {
            panic!("expected a plan diagnostic for {definition}");
        };
        assert_eq!(schema.message, message);
        assert_eq!(schema.span, Some(25..29));
        assert_eq!(logical, schema);
        assert_eq!(plan, schema);
    }
}

fn parse(source: &str) -> ast::Document {
    parse_ast_for_path(Path::new("named_types.schemaforge"), source).unwrap()
}

fn run_pass(name: &str, input: &str) -> String {
    (find_pass(name).unwrap().run)(input).unwrap()
}

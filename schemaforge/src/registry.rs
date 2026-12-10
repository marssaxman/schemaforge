use crate::error::Error;
use crate::ir;
use crate::passes;

pub struct PassSpec {
    pub name: &'static str,
    pub help: &'static str,
    pub run: fn(&str) -> Result<String, Error>,
}

pub fn all_passes() -> &'static [PassSpec] {
    &PASS_REGISTRY
}

pub fn find_pass(name: &str) -> Option<&'static PassSpec> {
    PASS_REGISTRY.iter().find(|spec| spec.name == name)
}

fn run_resolve(input: &str) -> Result<String, Error> {
    let ast = ir::ast::prototype::parse_kdl(input)?;
    let schema = passes::resolve::run(&ast)?;
    Ok(ir::schema::prototype::print_kdl(&schema))
}

fn resolve_schema(input: &str) -> Result<String, Error> {
    let ast = ir::ast::parse_kdl(input)?;
    let schema = passes::resolve_schema::run(&ast)?;
    Ok(ir::schema::print_kdl(&schema))
}

static PASS_REGISTRY: [PassSpec; 2] = [
    PassSpec {
        name: "resolve",
        help: "Resolve the prototype AST",
        run: run_resolve,
    },
    PassSpec {
        name: "resolve-schema",
        help: "Resolve and validate the source AST into schema IR",
        run: resolve_schema,
    },
];

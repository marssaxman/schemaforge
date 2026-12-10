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

fn lower_logical(input: &str) -> Result<String, Error> {
    let schema = ir::schema::parse_kdl(input)?;
    let logical =
        passes::lower_logical::run(&schema).map_err(Error::Logical)?;
    Ok(ir::logical::print_kdl(&logical))
}

fn plan_scan(input: &str) -> Result<String, Error> {
    let logical = ir::logical::parse_kdl(input)?;
    let plan = passes::plan_scan::run(&logical).map_err(Error::Plan)?;
    Ok(ir::plan::print_kdl(&plan))
}

static PASS_REGISTRY: [PassSpec; 4] = [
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
    PassSpec {
        name: "lower-logical",
        help: "Lower schema IR into backend-independent logical operations",
        run: lower_logical,
    },
    PassSpec {
        name: "plan-scan",
        help: "Plan vector storage, appends, and sequential scans",
        run: plan_scan,
    },
];

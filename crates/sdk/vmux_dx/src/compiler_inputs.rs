use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use syn::visit::{self, Visit};
use syn::{Expr, Item, Pat, Stmt};
use targets::{Compilation, SourceWrite};

#[path = "compiler_inputs/analysis.rs"]
mod analysis;
#[path = "compiler_inputs/discovery.rs"]
mod discovery;
#[path = "compiler_inputs/interfaces.rs"]
mod interfaces;
#[path = "compiler_inputs/project.rs"]
mod project;
#[path = "compiler_inputs/targets.rs"]
mod targets;

static CURRENT: OnceLock<CompilerInputs> = OnceLock::new();

#[derive(Default)]
pub(super) struct CompilerInputs {
    pub(super) workspace: PathBuf,
    pub(super) files: BTreeMap<PathBuf, String>,
    pub(super) aliases: BTreeMap<String, String>,
    pub(super) bindings: BTreeSet<String>,
    pub(super) included: BTreeSet<String>,
    pub(super) harness: String,
    pub(super) constructors: BTreeSet<String>,
    pub(super) mutexes: BTreeSet<String>,
    methods: BTreeMap<String, Vec<Compilation>>,
    pub(super) parameters: BTreeMap<String, usize>,
    pub(super) temporaries: BTreeSet<String>,
    pub(super) written: Vec<(String, Vec<String>, Option<usize>)>,
    pub(super) projects: BTreeMap<String, toml::Value>,
    project_writes: BTreeMap<String, Vec<SourceWrite>>,
    pub(super) local_paths: BTreeMap<String, (String, Vec<String>)>,
    pub(super) fixed_paths: BTreeMap<String, PathBuf>,
    pub(super) source_paths: BTreeMap<String, PathBuf>,
    pub(super) local_temporaries: BTreeMap<String, String>,
    pub(super) next_temporary: usize,
    pub(super) source_directory: PathBuf,
    pub(super) method: String,
    pub(super) constructor: bool,
    pub(super) uncertain: bool,
    pub(super) modules: BTreeSet<PathBuf>,
    pub(super) file_base: PathBuf,
    pub(super) module_base: PathBuf,
    pub(super) attribute_base: PathBuf,
}

pub(super) struct CurrentCompilerInputs(pub(super) &'static CompilerInputs);

impl Default for CurrentCompilerInputs {
    fn default() -> Self {
        Self(CURRENT.get_or_init(|| {
            let directory = env::current_dir().expect("source-audit directory");
            let root = directory
                .ancestors()
                .find(|path| path.join("Cargo.toml").is_file() && path.join("crates").is_dir())
                .expect("source-audit workspace");
            CompilerInputs::try_from(root).expect("verified compiler inputs")
        }))
    }
}

pub(super) struct InputOwner<'a>(pub(super) Option<&'a str>);

impl<'a> From<(&'a CompilerInputs, &Path)> for InputOwner<'a> {
    fn from((inputs, path): (&'a CompilerInputs, &Path)) -> Self {
        let path = if path.is_absolute() {
            path.to_path_buf()
        } else {
            inputs.workspace.join(path)
        };
        let Ok(path) = path.canonicalize() else {
            return Self(None);
        };
        Self(inputs.files.get(&path).map(String::as_str))
    }
}

impl TryFrom<&Path> for CompilerInputs {
    type Error = String;

    fn try_from(root: &Path) -> Result<Self, String> {
        let mut paths = Vec::new();
        discovery::paths(&root.join("crates"), &mut paths)?;
        for directory in ["examples", "patches", "website", "scripts"] {
            let directory = root.join(directory);
            if directory.is_dir() {
                discovery::paths(&directory, &mut paths)?;
            }
        }
        let mut inputs = Self {
            workspace: root.canonicalize().map_err(|error| error.to_string())?,
            ..Self::default()
        };
        for path in &paths {
            if path.extension().is_none_or(|extension| extension != "rs") {
                continue;
            }
            let source = discovery::regular(path)?;
            let Ok(file) = syn::parse_file(&source) else {
                continue;
            };
            discovery::discover(&mut inputs, root, path, &file)?;
        }
        discovery::refuse_modules(&inputs, &paths)?;
        Ok(inputs)
    }
}

impl<'ast> Visit<'ast> for CompilerInputs {
    fn visit_expr(&mut self, expression: &'ast Expr) {
        let attributes = analysis::expression_attributes(expression);
        let enabled = if self.harness.is_empty() {
            analysis::enabled(attributes, true, None)
        } else {
            analysis::effect_enabled(self, attributes)
        };
        if enabled {
            visit::visit_expr(self, expression);
        }
    }

    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        analysis::unknown(self);
        if !self.method.is_empty() || self.constructor {
            return;
        }
        visit::visit_item_use(self, item);
    }

    fn visit_impl_item_fn(&mut self, function: &'ast syn::ImplItemFn) {
        if self.harness.is_empty() {
            visit::visit_impl_item_fn(self, function);
            return;
        }
        if project::constructor(function, &self.harness)
            || function.sig.asyncness.is_some()
            || !analysis::enabled(&function.attrs, false, Some(true))
        {
            return;
        }
        let projects = self.projects.clone();
        self.uncertain = false;
        self.parameters.clear();
        self.written.clear();
        self.local_paths.clear();
        self.method = function.sig.ident.to_string();
        let mut position = 0;
        for input in &function.sig.inputs {
            if let syn::FnArg::Typed(input) = input {
                if let Pat::Ident(binding) = input.pat.as_ref() {
                    self.parameters.insert(binding.ident.to_string(), position);
                }
                position += 1;
            }
        }
        visit::visit_impl_item_fn(self, function);
        self.method.clear();
        self.parameters.clear();
        self.local_paths.clear();
        self.written.clear();
        self.projects = projects;
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if analysis::filesystem(self, call, false) {
            return;
        }
        if (!self.method.is_empty() || self.constructor)
            && !matches!(call.func.as_ref(), Expr::Path(value) if matches!(interfaces::external(self, &value.path).as_str(), "std::process::Command::new" | "std::path::PathBuf::from" | "tempfile::tempdir" | "std::fs::create_dir" | "std::fs::create_dir_all"))
        {
            analysis::unknown(self);
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        if self.method.is_empty()
            && !self.constructor
            && !self.methods.contains_key(&call.method.to_string())
            && let Expr::Path(receiver) = call.receiver.as_ref()
            && let Some(receiver) = receiver.path.get_ident()
            && self.bindings.remove(&receiver.to_string())
        {
            analysis::unknown(self);
        }
        if analysis::guarded(call)
            && let Expr::Call(operation) = call.receiver.as_ref()
            && analysis::filesystem(self, operation, true)
        {
            return;
        }
        let mechanical = analysis::guarded(call)
            || (matches!(call.method.to_string().as_str(), "output" | "status")
                && call.args.is_empty()
                && analysis::command(self, &call.receiver).is_some())
            || analysis::command(self, &Expr::MethodCall(call.clone())).is_some()
            || project::destination(self, &Expr::MethodCall(call.clone())).is_some()
            || project::fixed(self, &Expr::MethodCall(call.clone())).is_some();
        if (!self.method.is_empty() || self.constructor) && !mechanical {
            analysis::unknown(self);
        }
        visit::visit_expr_method_call(self, call);
        if !self.method.is_empty()
            && call.args.is_empty()
            && matches!(call.method.to_string().as_str(), "output" | "status")
        {
            analysis::compilation(self, &call.receiver);
        }
    }

    fn visit_expr_try(&mut self, expression: &'ast syn::ExprTry) {
        if let Expr::Call(operation) = expression.expr.as_ref()
            && analysis::filesystem(self, operation, true)
        {
            return;
        }
        visit::visit_expr_try(self, expression);
    }

    fn visit_expr_closure(&mut self, expression: &'ast syn::ExprClosure) {
        if self.harness.is_empty() {
            visit::visit_expr_closure(self, expression);
        }
    }

    fn visit_expr_async(&mut self, expression: &'ast syn::ExprAsync) {
        if self.harness.is_empty() {
            visit::visit_expr_async(self, expression);
        }
    }

    fn visit_expr_await(&mut self, expression: &'ast syn::ExprAwait) {
        if self.harness.is_empty() {
            visit::visit_expr_await(self, expression);
        } else {
            analysis::unknown(self);
        }
    }

    fn visit_expr_binary(&mut self, expression: &'ast syn::ExprBinary) {
        if self.harness.is_empty()
            || !matches!(expression.op, syn::BinOp::And(_) | syn::BinOp::Or(_))
        {
            visit::visit_expr_binary(self, expression);
            return;
        }
        self.visit_expr(&expression.left);
        let Some(value) = analysis::boolean(&expression.left) else {
            analysis::unknown(self);
            return;
        };
        if value == matches!(expression.op, syn::BinOp::And(_)) {
            self.visit_expr(&expression.right);
        }
    }

    fn visit_expr_while(&mut self, expression: &'ast syn::ExprWhile) {
        if self.harness.is_empty() {
            visit::visit_expr_while(self, expression);
            return;
        }
        analysis::unknown(self);
    }

    fn visit_expr_loop(&mut self, expression: &'ast syn::ExprLoop) {
        if self.harness.is_empty() {
            visit::visit_expr_loop(self, expression);
            return;
        }
        analysis::unknown(self);
    }

    fn visit_local(&mut self, local: &'ast syn::Local) {
        if !self.harness.is_empty() && !analysis::effect_enabled(self, &local.attrs) {
            return;
        }
        if let Pat::Ident(binding) = &local.pat {
            self.mutexes.remove(&binding.ident.to_string());
            let name = binding.ident.to_string();
            self.bindings.remove(&name);
            self.parameters.remove(&name);
            if let Some(value) = &local.init {
                project::local_origin(self, &name, &value.expr);
            }
            if let Some(value) = &local.init
                && let Expr::Call(call) = value.expr.as_ref()
                && let Expr::Path(path) = call.func.as_ref()
            {
                let path = interfaces::external(self, &path.path);
                if let Some((owner, method)) = path.rsplit_once("::")
                    && owner.rsplit("::").next() == Some(self.harness.as_str())
                    && self.constructors.contains(method)
                {
                    self.bindings.insert(name);
                }
            }
        }
        visit::visit_local(self, local);
    }

    fn visit_block(&mut self, block: &'ast syn::Block) {
        let bindings = self.bindings.clone();
        let parameters = self.parameters.clone();
        let local_paths = self.local_paths.clone();
        let fixed_paths = self.fixed_paths.clone();
        let local_temporaries = self.local_temporaries.clone();
        let mutexes = self.mutexes.clone();
        if !self.harness.is_empty() {
            interfaces::scope_items(self, block);
        }
        for statement in &block.stmts {
            self.visit_stmt(statement);
            if matches!(
                statement,
                Stmt::Expr(Expr::Return(_) | Expr::Break(_) | Expr::Continue(_), _)
            ) {
                analysis::unknown(self);
                break;
            }
        }
        self.bindings = bindings;
        self.parameters = parameters;
        self.local_paths = local_paths;
        self.fixed_paths = fixed_paths;
        self.local_temporaries = local_temporaries;
        self.mutexes = mutexes;
    }

    fn visit_stmt(&mut self, statement: &'ast Stmt) {
        if !self.harness.is_empty() && matches!(statement, Stmt::Item(Item::Fn(_))) {
            return;
        }
        visit::visit_stmt(self, statement);
    }

    fn visit_expr_assign(&mut self, assignment: &'ast syn::ExprAssign) {
        analysis::unknown(self);
        if let Expr::Path(path) = assignment.left.as_ref()
            && let Some(name) = path.path.get_ident()
        {
            self.bindings.remove(&name.to_string());
            self.parameters.remove(&name.to_string());
            self.local_paths.remove(&name.to_string());
            self.fixed_paths.remove(&name.to_string());
            self.local_temporaries.remove(&name.to_string());
        }
        visit::visit_expr_assign(self, assignment);
    }

    fn visit_expr_if(&mut self, expression: &'ast syn::ExprIf) {
        if self.harness.is_empty() {
            visit::visit_expr_if(self, expression);
        } else {
            self.bindings.clear();
            analysis::unknown(self);
        }
    }

    fn visit_expr_match(&mut self, expression: &'ast syn::ExprMatch) {
        if self.harness.is_empty() {
            visit::visit_expr_match(self, expression);
        } else {
            self.bindings.clear();
            analysis::unknown(self);
        }
    }

    fn visit_expr_for_loop(&mut self, expression: &'ast syn::ExprForLoop) {
        targets::visit_for_loop(self, expression);
    }

    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        if item
            .attrs
            .iter()
            .any(|attribute| attribute.path().is_ident("macro_use"))
        {
            analysis::unknown(self);
        }
        if !self.method.is_empty() || self.constructor {
            analysis::unknown(self);
            return;
        }
        if !analysis::enabled(&item.attrs, true, None) {
            return;
        }
        let mut override_path = None;
        for attribute in &item.attrs {
            if attribute.path().is_ident("path")
                && let syn::Meta::NameValue(value) = &attribute.meta
                && let Expr::Lit(value) = &value.value
                && let syn::Lit::Str(path) = &value.lit
            {
                override_path = Some(path.value());
            }
        }
        if let Some((_, items)) = &item.content {
            let previous = self.module_base.clone();
            let attribute = self.attribute_base.clone();
            self.module_base = match override_path {
                Some(path) => self.attribute_base.join(path),
                None => self.module_base.join(item.ident.to_string()),
            };
            self.attribute_base = self.module_base.clone();
            for item in items {
                self.visit_item(item);
            }
            self.module_base = previous;
            self.attribute_base = attribute;
        } else if let Some(path) = override_path {
            self.modules.insert(self.attribute_base.join(path));
        } else {
            self.modules
                .insert(self.module_base.join(format!("{}.rs", item.ident)));
            self.modules
                .insert(self.module_base.join(item.ident.to_string()).join("mod.rs"));
        }
    }

    fn visit_macro(&mut self, value: &'ast syn::Macro) {
        if value.path.is_ident("macro_rules") {
            analysis::unknown(self);
        }
        if (!self.method.is_empty() || self.constructor)
            && !matches!(
                value.path.get_ident().map(ToString::to_string).as_deref(),
                Some("format" | "env")
            )
        {
            analysis::unknown(self);
        }
        if value.path.is_ident("include")
            && let Ok(path) = syn::parse2::<syn::LitStr>(value.tokens.clone())
        {
            self.modules.insert(self.file_base.join(path.value()));
        }
        visit::visit_macro(self, value);
    }
}

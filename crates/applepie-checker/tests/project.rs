use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use applepie_checker::{
    analyze_configured_project, analyze_configured_project_with_sources_and_options,
    analyze_project, analyze_project_with, discover_project_manifest, load_project_config,
    Acceptance, AnalysisOptions, AssumptionReason, DeclId, InterfacePolicy, ModuleId,
    ProjectOptions, ProtocolSourceId, PythonVersion,
};

fn project_dir(name: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("applepie-{name}-{nonce}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn configured_project(base: &std::path::Path, name: &str, dependencies: &str) -> PathBuf {
    let dir = base.join(name);
    let package = dir.join("src").join(name);
    fs::create_dir_all(&package).unwrap();
    fs::write(package.join("__init__.py"), "").unwrap();
    fs::write(
        dir.join("applepie.toml"),
        format!("[project]\nname = \"{name}\"\nsource-root = \"src\"\n{dependencies}"),
    )
    .unwrap();
    dir
}

#[test]
fn configured_profile_and_interface_policy_are_explicit() {
    let base = project_dir("profile-policy");
    let root = configured_project(
        &base,
        "orchard",
        "python-version = \"3.15\"\nrequire-implementations = true\n",
    );
    fs::write(root.join("src/orchard/api.pyi"), "value: int\n").unwrap();
    let config = load_project_config(&root).unwrap();
    assert_eq!(config.python_version, PythonVersion::Py315);
    let analysis = analyze_configured_project(&config, None).unwrap();
    assert_eq!(analysis.python_version, PythonVersion::Py315);
    assert_eq!(analysis.acceptance(), Acceptance::Rejected);
    assert_eq!(analysis.assumptions().count(), 1);
    let report_only = analyze_configured_project_with_sources_and_options(
        &config,
        None,
        &Default::default(),
        Some(&AnalysisOptions {
            python_version: PythonVersion::Py315,
            interface_policy: InterfacePolicy::ReportAssumptions,
        }),
    )
    .unwrap();
    assert_eq!(report_only.acceptance(), Acceptance::CheckedWithAssumptions);
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn monomorphized_project_types_specialize_imported_generic_bodies() {
    let base = project_dir("concrete-import");
    let root = configured_project(&base, "orchard", "");
    let package = root.join("src/orchard");
    fs::write(
        package.join("api.py"),
        "def identity[T](value: T) -> T:\n    local: T = value\n    return local\n",
    )
    .unwrap();
    fs::write(
        package.join("main.py"),
        "from orchard.api import identity\nanswer: int = identity(1)\n",
    )
    .unwrap();
    let analysis = analyze_configured_project(&load_project_config(&root).unwrap(), None).unwrap();
    assert_eq!(analysis.acceptance(), Acceptance::Checked);
    let concrete = analysis.monomorphized_types().unwrap();
    assert!(concrete.bindings.iter().any(|binding| {
        binding.module.as_str() == "orchard.api"
            && binding.name == "local"
            && binding.ty.display() == "int"
    }));
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn monomorphized_project_types_keep_same_named_generic_classes_distinct() {
    let base = project_dir("concrete-classes");
    let root = configured_project(&base, "orchard", "");
    let package = root.join("src/orchard");
    let declaration = concat!(
        "class Box[T]:\n",
        "    value: T\n",
        "    def __init__(self, value: T) -> None:\n",
        "        initial: T = value\n",
        "        self.value = initial\n",
        "    def get(self) -> T:\n",
        "        local: T = self.value\n",
        "        return local\n",
    );
    fs::write(package.join("left.py"), declaration).unwrap();
    fs::write(package.join("right.py"), declaration).unwrap();
    fs::write(
        package.join("main.py"),
        concat!(
            "from orchard.left import Box as Left\n",
            "from orchard.right import Box as Right\n",
            "left: Left[int] = Left(1)\n",
            "right: Right[str] = Right(\"s\")\n",
            "a: int = left.get()\n",
            "b: str = right.get()\n",
        ),
    )
    .unwrap();
    let analysis = analyze_configured_project(&load_project_config(&root).unwrap(), None).unwrap();
    assert_eq!(analysis.acceptance(), Acceptance::Checked);
    let concrete = analysis.monomorphized_types().unwrap();
    assert!(concrete.bindings.iter().any(|binding| {
        binding.module.as_str() == "orchard.left"
            && binding.name == "local"
            && binding.ty.display() == "int"
    }));
    assert!(concrete.bindings.iter().any(|binding| {
        binding.module.as_str() == "orchard.left"
            && binding.name == "initial"
            && binding.ty.display() == "int"
    }));
    assert!(concrete.bindings.iter().any(|binding| {
        binding.module.as_str() == "orchard.right"
            && binding.name == "local"
            && binding.ty.display() == "str"
    }));
    assert!(concrete.bindings.iter().any(|binding| {
        binding.module.as_str() == "orchard.right"
            && binding.name == "initial"
            && binding.ty.display() == "str"
    }));
    assert!(concrete.functions.iter().any(|function| {
        function.declaration.module.as_str() == "orchard.left"
            && function.declaration.name == "orchard.left::Box.get"
            && function.return_type.display() == "int"
    }));
    assert!(concrete.functions.iter().any(|function| {
        function.declaration.module.as_str() == "orchard.right"
            && function.declaration.name == "orchard.right::Box.get"
            && function.return_type.display() == "str"
    }));
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn project_diagnostics_keep_exact_ranges_in_their_own_files() {
    let base = project_dir("diagnostic-ranges");
    let root = configured_project(&base, "orchard", "");
    let package = root.join("src/orchard");
    let api = package.join("api.py");
    fs::write(&api, "value: int = \"bad\"\n").unwrap();
    fs::write(
        package.join("main.py"),
        "from orchard.api import value\ncopy: int = value\n",
    )
    .unwrap();

    let analysis = analyze_configured_project(&load_project_config(&root).unwrap(), None).unwrap();
    let diagnostic = analysis
        .diagnostics
        .iter()
        .find(|entry| entry.path.ends_with("orchard/api.py"))
        .expect("api diagnostic");
    assert_eq!(diagnostic.diagnostic.code.code(), "AP2010");
    assert_eq!(diagnostic.diagnostic.range().start, 0);
    assert_eq!(diagnostic.diagnostic.range().end, 5);

    fs::remove_dir_all(base).unwrap();
}

#[test]
fn project_protocol_inheritance_keeps_flattened_methods_on_canonical_types() {
    let dir = project_dir("protocol-inheritance");
    let path = dir.join("protocols.py");
    fs::write(
        &path,
        concat!(
            "class Readable(Protocol):\n",
            "    def read(self) -> int:\n",
            "        return 0\n",
            "\n",
            "class Seekable(Readable, Protocol):\n",
            "    def seek(self, pos: int) -> None:\n",
            "        return None\n",
            "\n",
            "class File:\n",
            "    def read(self) -> int:\n",
            "        return 0\n",
            "    def seek(self, pos: int) -> None:\n",
            "        return None\n",
            "\n",
            "f: Seekable = File()\n",
            "n: int = f.read()\n",
        ),
    )
    .unwrap();

    let analysis = analyze_project(&path).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:#?}",
        analysis.diagnostics
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn configured_projects_require_python_3_15() {
    let base = project_dir("dependency-profile");
    let dependency = configured_project(&base, "future", "python-version = \"3.15\"\n");
    fs::write(dependency.join("src/future/api.py"), "value: int = 1\n").unwrap();
    let root = configured_project(
        &base,
        "orchard",
        "\n[dependencies]\nfuture = { path = \"../future\" }\n",
    );
    let config = load_project_config(&root).unwrap();
    let analysis = analyze_configured_project(&config, None).unwrap();
    assert_eq!(analysis.python_version, PythonVersion::Py315);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:#?}",
        analysis.diagnostics
    );
    fs::write(
        dependency.join("applepie.toml"),
        "[project]\nname = \"future\"\nsource-root = \"src\"\npython-version = \"3.14\"\n",
    )
    .unwrap();
    assert!(load_project_config(&root)
        .unwrap_err()
        .to_string()
        .contains("unsupported Python version '3.14'"));
    fs::write(
        root.join("applepie.toml"),
        "[project]\nname = \"orchard\"\nsource-root = \"src\"\npython-version = \"3.14\"\n",
    )
    .unwrap();
    assert!(load_project_config(&root)
        .unwrap_err()
        .to_string()
        .contains("unsupported Python version '3.14'"));
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn verified_predicate_proof_survives_reexport_but_unverified_body_does_not() {
    let base = project_dir("predicate-proof");
    let root = configured_project(&base, "orchard", "");
    let package = root.join("src/orchard");
    let guards = package.join("guards.py");
    fs::write(
        &guards,
        "from typing import TypeIs\ndef is_int(value: int | str) -> TypeIs[int]:\n    return isinstance(value, int)\n",
    )
    .unwrap();
    fs::write(
        package.join("api.py"),
        "from orchard.guards import is_int\n__all__ = [\"is_int\"]\n",
    )
    .unwrap();
    fs::write(
        package.join("main.py"),
        "from orchard.api import is_int\ndef use(value: int | str) -> int:\n    if is_int(value):\n        return value + 1\n    return 0\n",
    )
    .unwrap();
    let config = load_project_config(&root).unwrap();
    let checked = analyze_configured_project(&config, None).unwrap();
    assert!(checked.diagnostics.is_empty(), "{:#?}", checked.diagnostics);

    fs::write(
        &guards,
        "from typing import TypeIs\ndef is_int(value: int | str) -> TypeIs[int]:\n    return True\n",
    )
    .unwrap();
    let rejected = analyze_configured_project(&config, None).unwrap();
    assert!(
        rejected
            .diagnostics
            .iter()
            .any(|entry| entry.path.ends_with("guards.py")
                && entry.diagnostic.code.code() == "AP1014"),
        "{:#?}",
        rejected.diagnostics
    );
    assert!(rejected.diagnostics.iter().any(|entry| {
        entry.path.ends_with("main.py") && entry.diagnostic.code.code() == "AP2050"
    }));
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn declaration_only_predicate_does_not_manufacture_a_proof() {
    let dir = project_dir("predicate-stub");
    fs::write(
        dir.join("guards.pyi"),
        "from typing import TypeIs\ndef is_int(value: int | str) -> TypeIs[int]:\n    ...\n",
    )
    .unwrap();
    fs::write(
        dir.join("main.py"),
        "from guards import is_int\ndef use(value: int | str) -> int:\n    if is_int(value):\n        return value + 1\n    return 0\n",
    )
    .unwrap();
    let analysis = analyze_project(dir.join("main.py")).unwrap();
    assert!(analysis.diagnostics.iter().any(|entry| {
        entry.path.ends_with("guards.pyi") && entry.diagnostic.code.code() == "AP1014"
    }));
    assert!(analysis.diagnostics.iter().any(|entry| {
        entry.path.ends_with("main.py") && entry.diagnostic.code.code() == "AP2050"
    }));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn configured_projects_load_and_check_direct_local_dependencies() {
    let base = project_dir("configured");
    let geometry = configured_project(&base, "geometry", "");
    fs::write(
        geometry.join("src/geometry/point.py"),
        "def coordinate() -> int:\n    return 7\n",
    )
    .unwrap();
    let orchard = configured_project(
        &base,
        "orchard",
        "\n[dependencies]\ngeometry = { path = \"../geometry\" }\n",
    );
    fs::write(
        orchard.join("src/orchard/main.py"),
        "import geometry.point as point\nvalue: int = point.coordinate()\n",
    )
    .unwrap();

    let config = load_project_config(orchard.join("applepie.toml")).unwrap();
    assert_eq!(config.name, "orchard");
    assert_eq!(config.dependencies.len(), 1);
    assert_eq!(config.dependencies[0].name, "geometry");
    let analysis =
        analyze_configured_project(&config, Some(&orchard.join("src/orchard/main.py"))).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:#?}",
        analysis.diagnostics
    );
    assert_eq!(
        analysis
            .files
            .iter()
            .map(|file| file.module.as_str())
            .collect::<Vec<_>>(),
        vec!["geometry", "geometry.point", "orchard.main"]
    );
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn configured_projects_reject_undeclared_transitive_visibility() {
    let base = project_dir("transitive");
    let storage = configured_project(&base, "storage", "");
    fs::write(
        storage.join("src/storage/api.py"),
        "def load() -> int:\n    return 1\n",
    )
    .unwrap();
    let geometry = configured_project(
        &base,
        "geometry",
        "\n[dependencies]\nstorage = { path = \"../storage\" }\n",
    );
    fs::write(
        geometry.join("src/geometry/use_storage.py"),
        "from storage.api import load\nvalue: int = load()\n",
    )
    .unwrap();
    let orchard = configured_project(
        &base,
        "orchard",
        "\n[dependencies]\ngeometry = { path = \"../geometry\" }\n",
    );
    fs::write(
        orchard.join("src/orchard/main.py"),
        "from storage.api import load\nvalue: int = load()\n",
    )
    .unwrap();

    let config = load_project_config(&orchard).unwrap();
    let analysis = analyze_configured_project(&config, None).unwrap();
    assert!(analysis.diagnostics.iter().any(|entry| {
        entry.path.ends_with("orchard/main.py")
            && entry.diagnostic.code.code() == "AP3002"
            && entry.diagnostic.message.contains("storage")
    }));
    assert!(!analysis.diagnostics.iter().any(|entry| {
        entry.path.ends_with("geometry/use_storage.py") && entry.diagnostic.code.code() == "AP3002"
    }));
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn manifest_schema_and_dependency_names_are_strict() {
    let base = project_dir("manifest-errors");
    let dependency = configured_project(&base, "actual", "");
    let root = configured_project(
        &base,
        "root",
        "\n[dependencies]\nexpected = { path = \"../actual\" }\n",
    );
    let mismatch = load_project_config(&root).unwrap_err().to_string();
    assert!(mismatch.contains("does not match project.name 'actual'"));

    fs::write(
        root.join("applepie.toml"),
        "[project]\nname = \"root\"\nsource-root = \"src\"\nmisspelled = true\n",
    )
    .unwrap();
    let unknown = load_project_config(&root).unwrap_err().to_string();
    assert!(unknown.contains("unknown field `misspelled`"));
    assert!(dependency.exists());
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn nearest_manifest_discovery_walks_up_from_files() {
    let base = project_dir("manifest-discovery");
    let root = configured_project(&base, "orchard", "");
    let file = root.join("src/orchard/main.py");
    fs::write(&file, "value: int = 1\n").unwrap();
    assert_eq!(
        discover_project_manifest(&file)
            .unwrap()
            .canonicalize()
            .unwrap(),
        root.join("applepie.toml").canonicalize().unwrap()
    );
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn manifest_and_module_cycles_terminate_with_canonical_roots() {
    let base = project_dir("configured-cycle");
    let left = configured_project(
        &base,
        "left",
        "\n[dependencies]\nright = { path = \"../right\" }\n",
    );
    let right = configured_project(
        &base,
        "right",
        "\n[dependencies]\nleft = { path = \"../left\" }\n",
    );
    fs::write(
        left.join("src/left/api.py"),
        "from right.api import right_value\ndef left_value() -> int:\n    return right_value()\n",
    )
    .unwrap();
    fs::write(
        right.join("src/right/api.py"),
        "from left.api import left_value\ndef right_value() -> int:\n    return 1\n",
    )
    .unwrap();

    let config = load_project_config(&left).unwrap();
    let analysis = analyze_configured_project(&config, None).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:#?}",
        analysis.diagnostics
    );
    assert_eq!(analysis.files.len(), 4);
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn distinct_paths_cannot_claim_the_same_project_name() {
    let base = project_dir("duplicate-project-name");
    let first = configured_project(&base, "first", "");
    let second = configured_project(&base, "second", "");
    fs::write(
        second.join("applepie.toml"),
        "[project]\nname = \"first\"\nsource-root = \"src\"\n",
    )
    .unwrap();
    fs::rename(second.join("src/second"), second.join("src/first")).unwrap();
    let root = configured_project(
        &base,
        "root",
        concat!(
            "\n[dependencies]\n",
            "first = { path = \"../first\" }\n",
            "second_name = { path = \"../second\" }\n",
        ),
    );
    let error = load_project_config(root).unwrap_err().to_string();
    assert!(error.contains("project name 'first' is declared by both"));
    assert!(first.exists());
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn module_objects_support_dotted_alias_and_read_only_member_access() {
    let dir = project_dir("module-objects");
    let package = dir.join("storage");
    fs::create_dir_all(&package).unwrap();
    fs::write(package.join("__init__.py"), "").unwrap();
    fs::write(
        package.join("backend.py"),
        concat!(
            "answer: int = 42\n",
            "def connect(value: int) -> str:\n",
            "    return \"ok\"\n",
        ),
    )
    .unwrap();
    fs::write(
        dir.join("consumer.py"),
        concat!(
            "import storage.backend\n",
            "import storage.backend as backend\n",
            "answer: int = storage.backend.answer\n",
            "result: str = backend.connect(answer)\n",
        ),
    )
    .unwrap();

    let clean = analyze_project(dir.join("consumer.py")).unwrap();
    assert!(clean.diagnostics.is_empty(), "{:#?}", clean.diagnostics);
    let consumer = clean
        .files
        .iter()
        .find(|file| file.path.ends_with("consumer.py"))
        .unwrap();
    let (_, module_ty) = consumer.types.type_at(7).unwrap();
    assert_eq!(module_ty.display(), "module[storage]");

    fs::write(
        dir.join("consumer.py"),
        "import storage.backend as backend\nbackend.answer = 1\n",
    )
    .unwrap();
    let read_only = analyze_project(dir.join("consumer.py")).unwrap();
    assert!(read_only.diagnostics.iter().any(|entry| {
        entry.diagnostic.code.code() == "AP2041"
            && entry.diagnostic.message.contains("read-only module member")
    }));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn static_all_controls_private_and_imported_reexports() {
    let dir = project_dir("module-exports");
    let package = dir.join("storage");
    fs::create_dir_all(&package).unwrap();
    fs::write(
        package.join("backend.py"),
        concat!(
            "class Backend:\n",
            "    def value(self) -> int:\n",
            "        return 1\n",
            "_secret: int = 1\n",
            "__all__ = [\"Backend\", \"_secret\"]\n",
        ),
    )
    .unwrap();
    fs::write(
        package.join("__init__.py"),
        concat!(
            "from .backend import Backend as Backend\n",
            "from .backend import _secret as renamed_secret\n",
            "local: int = 2\n",
            "_private: int = 3\n",
            "__all__ = [\"Backend\", \"renamed_secret\", \"_private\"]\n",
        ),
    )
    .unwrap();
    fs::write(
        dir.join("consumer.py"),
        concat!(
            "from storage import Backend, renamed_secret, _private\n",
            "item: Backend = Backend()\n",
            "one: int = renamed_secret\n",
            "two: int = _private\n",
        ),
    )
    .unwrap();

    let clean = analyze_project(dir.join("consumer.py")).unwrap();
    assert!(clean.diagnostics.is_empty(), "{:#?}", clean.diagnostics);
    let interface = clean.module_interface(&ModuleId::new("storage")).unwrap();
    assert!(interface.export("local").is_none());
    let backend = interface.export("Backend").unwrap();
    assert_eq!(backend.origin, ModuleId::new("storage.backend"));
    assert_eq!(
        backend.declaration.as_ref().unwrap().to_string(),
        "storage.backend::Backend"
    );
    let secret = interface.export("renamed_secret").unwrap();
    assert_eq!(secret.origin, ModuleId::new("storage.backend"));
    assert_eq!(
        secret.declaration.as_ref().unwrap().to_string(),
        "storage.backend::_secret"
    );

    fs::write(dir.join("bad.py"), "from storage import local\n").unwrap();
    let hidden = analyze_project(dir.join("bad.py")).unwrap();
    assert!(hidden
        .diagnostics
        .iter()
        .any(|entry| entry.diagnostic.code.code() == "AP3001"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn invalid_static_all_shapes_fail_closed() {
    let dir = project_dir("invalid-all");
    fs::write(
        dir.join("exports.py"),
        "value: int = 1\n__all__ = [\"value\", \"value\", \"missing\", 1]\n",
    )
    .unwrap();
    fs::write(dir.join("consumer.py"), "from exports import value\n").unwrap();
    let analysis = analyze_project(&dir).unwrap();
    let messages = analysis
        .diagnostics
        .iter()
        .filter(|entry| entry.path.ends_with("exports.py"))
        .map(|entry| entry.diagnostic.message.as_str())
        .collect::<Vec<_>>();
    assert!(messages.iter().any(|message| message.contains("duplicate")));
    assert!(messages
        .iter()
        .any(|message| message.contains("unresolved")));
    assert!(messages
        .iter()
        .any(|message| message.contains("constant string")));
    assert!(analysis.diagnostics.iter().any(|entry| {
        entry.path.ends_with("consumer.py") && entry.diagnostic.code.code() == "AP3001"
    }));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cross_module_functions_protocols_and_aliases_resolve() {
    let dir = project_dir("imports");
    fs::write(
        dir.join("api.py"),
        concat!(
            "from typing import Protocol\n",
            "type Pair[T] = tuple[T, T]\n",
            "class HasValue(Protocol):\n",
            "    value: int\n",
            "def identity(x: int) -> int:\n",
            "    return x\n",
        ),
    )
    .unwrap();
    fs::write(
        dir.join("consumer.py"),
        concat!(
            "from api import HasValue, Pair, identity\n",
            "class Item(HasValue):\n",
            "    value: int\n",
            "pair: Pair[int] = (1, 2)\n",
            "answer: int = identity(pair[0])\n",
        ),
    )
    .unwrap();
    let analysis = analyze_project(&dir).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn comma_imports_expose_qualified_project_types_and_values() {
    let dir = project_dir("qualified-imports");
    fs::write(
        dir.join("producer.py"),
        "type Count = int\nclass Point:\n    pass\nclass Box[T]:\n    value: T\n    def __init__(self, value: T) -> None:\n        self.value = value\n",
    ).unwrap();
    fs::write(dir.join("helper.py"), "label: str = \"ready\"\n").unwrap();
    fs::create_dir_all(dir.join("pkg")).unwrap();
    fs::write(dir.join("pkg/__init__.py"), "").unwrap();
    fs::write(dir.join("pkg/sub.py"), "class Nested:\n    pass\n").unwrap();
    fs::write(
        dir.join("consumer.py"),
        "import producer as p, helper as h, pkg.sub\ndef keep(value: p.Point) -> p.Point:\n    return value\ndef keep_box(value: p.Box[int]) -> p.Box[int]:\n    return value\ndef keep_nested(value: pkg.sub.Nested) -> pkg.sub.Nested:\n    return value\ncount: p.Count = 1\nlabel: str = h.label\n",
    ).unwrap();
    let analysis = analyze_project(dir.join("consumer.py")).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:#?}",
        analysis.diagnostics
    );
    fs::write(
        dir.join("consumer.py"),
        "import producer as p\ndef bad(value: p.Box) -> None:\n    pass\n",
    )
    .unwrap();
    let invalid = analyze_project(dir.join("consumer.py")).unwrap();
    assert!(
        invalid
            .diagnostics
            .iter()
            .any(|entry| entry.diagnostic.code.code() == "AP2001"),
        "{:#?}",
        invalid.diagnostics
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn unpacked_module_bindings_are_exported_with_position_types() {
    let dir = project_dir("unpacked-exports");
    fs::write(dir.join("producer.py"), "first, second = (1, \"x\")\n").unwrap();
    fs::write(
        dir.join("consumer.py"),
        "from producer import first, second\nnumber: int = first\nword: str = second\n",
    )
    .unwrap();
    let analysis = analyze_project(dir.join("consumer.py")).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:#?}",
        analysis.diagnostics
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn chained_module_bindings_are_exported() {
    let dir = project_dir("chained-exports");
    fs::write(dir.join("producer.py"), "first = second = 3\n").unwrap();
    fs::write(
        dir.join("consumer.py"),
        "from producer import (first, second)\na: int = first\nb: int = second\n",
    )
    .unwrap();
    let analysis = analyze_project(dir.join("consumer.py")).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:#?}",
        analysis.diagnostics
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn nested_and_assignment_expression_module_bindings_are_exported() {
    let dir = project_dir("pattern-walrus-exports");
    fs::write(
        dir.join("producer.py"),
        "flag, (number, text) = (True, (2, \"x\"))\nlength: int = (size := 3)\n",
    )
    .unwrap();
    fs::write(
        dir.join("consumer.py"),
        "from producer import number, text, size\nn: int = number\ns: str = text\nz: int = size\n",
    )
    .unwrap();
    let analysis = analyze_project(dir.join("consumer.py")).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:#?}",
        analysis.diagnostics
    );
    fs::write(
        dir.join("producer.py"),
        "flag: bool = True\nflag or (size := 3)\n",
    )
    .unwrap();
    fs::write(
        dir.join("consumer.py"),
        "from producer import size\nvalue: int = size\n",
    )
    .unwrap();
    let conditional = analyze_project(dir.join("consumer.py")).unwrap();
    assert!(
        conditional
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.diagnostic.message.contains("size")),
        "short-circuited module bindings cannot be exported"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn stub_contract_is_consumed_and_implementation_is_checked() {
    let dir = project_dir("stubs");
    fs::write(
        dir.join("service.py"),
        "def fetch(key: str) -> int:\n    return 1\n",
    )
    .unwrap();
    fs::write(
        dir.join("service.pyi"),
        "def fetch(key: str) -> int:\n    ...\n",
    )
    .unwrap();
    fs::write(
        dir.join("ok.py"),
        "from service import fetch\nvalue: int = fetch(\"x\")\n",
    )
    .unwrap();
    let clean = analyze_project(&dir).unwrap();
    assert!(clean.diagnostics.is_empty(), "{:?}", clean.diagnostics);
    let pairs = clean.interface_pairs().collect::<Vec<_>>();
    assert_eq!(pairs.len(), 1);
    assert!(pairs[0].interface.ends_with("service.pyi"));
    assert!(pairs[0]
        .implementation
        .as_ref()
        .is_some_and(|path| path.ends_with("service.py")));
    assert_eq!(clean.contract_mismatches().count(), 0);
    assert!(clean
        .files
        .iter()
        .any(|file| file.path.ends_with("service.py")));
    assert!(clean
        .files
        .iter()
        .any(|file| file.path.ends_with("service.pyi")));

    fs::write(dir.join("bad.py"), "from service import absent\n").unwrap();
    let bad = analyze_project(&dir).unwrap();
    assert!(bad
        .diagnostics
        .iter()
        .any(|entry| entry.path.ends_with("bad.py") && entry.diagnostic.code.code() == "AP3001"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn interface_only_modules_are_declaration_only_and_consumable() {
    let dir = project_dir("interface-only");
    fs::write(
        dir.join("service.pyi"),
        concat!(
            "DEFAULT: int\n",
            "class Marker:\n",
            "    pass\n",
            "def fetch(key: str) -> int:\n",
            "    pass\n",
            "__all__ = [\"DEFAULT\", \"Marker\", \"fetch\"]\n",
        ),
    )
    .unwrap();
    fs::write(
        dir.join("consumer.py"),
        "from service import DEFAULT, Marker, fetch\nvalue: int = fetch(\"x\") + DEFAULT\nitem: Marker = Marker()\n",
    )
    .unwrap();
    let clean = analyze_project(&dir).unwrap();
    assert!(clean.diagnostics.is_empty(), "{:#?}", clean.diagnostics);

    fs::write(
        dir.join("service.pyi"),
        "def fetch(key: str) -> int:\n    return 1\n",
    )
    .unwrap();
    let executable = analyze_project(&dir).unwrap();
    assert!(executable.diagnostics.iter().any(|entry| {
        entry.path.ends_with("service.pyi")
            && entry.diagnostic.code.code() == "AP1008"
            && entry.diagnostic.message.contains("exactly `...`")
    }));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn paired_interface_contract_reports_callable_and_class_mismatches() {
    let dir = project_dir("interface-contract");
    fs::write(
        dir.join("service.pyi"),
        concat!(
            "class Store:\n",
            "    def get(self, key: str) -> int:\n",
            "        ...\n",
            "def fetch(key: str) -> int:\n",
            "    ...\n",
        ),
    )
    .unwrap();
    fs::write(
        dir.join("service.py"),
        concat!(
            "class Store:\n",
            "    def get(self, key: int) -> str:\n",
            "        return \"bad\"\n",
            "def fetch(key: int) -> str:\n",
            "    return \"bad\"\n",
        ),
    )
    .unwrap();
    fs::write(
        dir.join("consumer.py"),
        "from service import fetch\nvalue: int = fetch(\"key\")\n",
    )
    .unwrap();
    let analysis = analyze_project(&dir).unwrap();
    let messages = analysis
        .diagnostics
        .iter()
        .filter(|entry| entry.path.ends_with("service.py"))
        .map(|entry| entry.diagnostic.message.as_str())
        .collect::<Vec<_>>();
    assert!(messages
        .iter()
        .any(|message| message.contains("implementation export 'fetch'")));
    assert!(messages.iter().any(|message| message.contains("Store.get")));
    assert!(!analysis
        .diagnostics
        .iter()
        .any(|entry| entry.path.ends_with("consumer.py")));
    let fetch_diagnostic = analysis
        .diagnostics
        .iter()
        .find(|entry| {
            entry.path.ends_with("service.py")
                && entry
                    .diagnostic
                    .message
                    .contains("implementation export 'fetch'")
        })
        .expect("fetch mismatch should be reported on its implementation");
    let implementation_source = fs::read_to_string(dir.join("service.py")).unwrap();
    let implementation_range = fetch_diagnostic.diagnostic.range();
    assert_eq!(
        &implementation_source
            [implementation_range.start as usize..implementation_range.end as usize],
        "def"
    );
    assert_eq!(
        fetch_diagnostic.diagnostic.rule_id(),
        Some("AP-RULE-INTERFACE-CONTRACT-001")
    );
    assert!(fetch_diagnostic
        .diagnostic
        .remedy()
        .unwrap()
        .contains("match the interface"));
    let related = fetch_diagnostic.diagnostic.related();
    assert_eq!(related.len(), 1);
    assert!(related[0].path.ends_with("service.pyi"));
    let interface_source = fs::read_to_string(dir.join("service.pyi")).unwrap();
    let interface_range = related[0].range();
    assert_eq!(
        &interface_source[interface_range.start as usize..interface_range.end as usize],
        "def"
    );
    let mismatches = analysis.contract_mismatches().collect::<Vec<_>>();
    assert_eq!(mismatches.len(), 2);
    assert!(mismatches
        .iter()
        .all(|mismatch| mismatch.interface_path.ends_with("service.pyi")));

    let inspection = analyze_project_with(
        &dir,
        &ProjectOptions {
            verify_interfaces: false,
            ..ProjectOptions::default()
        },
    )
    .unwrap();
    assert!(
        inspection.diagnostics.is_empty(),
        "{:#?}",
        inspection.diagnostics
    );
    assert_eq!(inspection.contract_mismatches().count(), 0);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn module_objects_satisfy_structural_protocols() {
    let dir = project_dir("module-protocol");
    fs::write(
        dir.join("backend.py"),
        concat!(
            "limit: int = 3\n",
            "class Client:\n",
            "    def ping(self) -> int:\n",
            "        return 1\n",
            "def connect(path: str) -> int:\n",
            "    return limit\n",
        ),
    )
    .unwrap();
    fs::write(
        dir.join("consumer.py"),
        concat!(
            "from typing import Callable, Protocol\n",
            "from backend import Client\n",
            "import backend\n",
            "class BackendModule(Protocol):\n",
            "    connect: Callable[[str], int]\n",
            "    Client: type[Client]\n",
            "    limit: int\n",
            "checked: BackendModule = backend\n",
            "class BackendMethods(Protocol):\n",
            "    def connect(self, path: str) -> int:\n",
            "        return 0\n",
            "checked_methods: BackendMethods = backend\n",
        ),
    )
    .unwrap();
    let clean = analyze_project(dir.join("consumer.py")).unwrap();
    assert!(clean.diagnostics.is_empty(), "{:#?}", clean.diagnostics);
    let protocol = DeclId::new(ModuleId::new("consumer"), "BackendModule");
    let evidence = clean
        .protocol_conformance(
            ProtocolSourceId::Module(ModuleId::new("backend")),
            &protocol,
        )
        .unwrap();
    assert_eq!(
        evidence
            .members
            .iter()
            .map(|member| member.name.as_str())
            .collect::<Vec<_>>(),
        vec!["Client", "connect", "limit"]
    );

    fs::write(
        dir.join("backend.py"),
        concat!(
            "limit: str = \"bad\"\n",
            "class Client:\n",
            "    def ping(self) -> int:\n",
            "        return 1\n",
            "def connect(path: int) -> str:\n",
            "    return \"bad\"\n",
        ),
    )
    .unwrap();
    let mismatch = analyze_project(dir.join("consumer.py")).unwrap();
    assert!(mismatch.diagnostics.iter().any(|entry| {
        entry.path.ends_with("consumer.py") && entry.diagnostic.code.code() == "AP2010"
    }));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn nested_module_exports_compose_through_nested_protocols() {
    let dir = project_dir("nested-module-protocol");
    let package = dir.join("plugins");
    fs::create_dir_all(&package).unwrap();
    fs::write(package.join("backend.py"), "version: int = 1\n").unwrap();
    fs::write(
        package.join("__init__.py"),
        "import plugins.backend as backend\n__all__ = [\"backend\"]\n",
    )
    .unwrap();
    fs::write(
        dir.join("consumer.py"),
        concat!(
            "from typing import Protocol\n",
            "import plugins\n",
            "class Backend(Protocol):\n",
            "    version: int\n",
            "class Plugins(Protocol):\n",
            "    backend: Backend\n",
            "checked: Plugins = plugins\n",
        ),
    )
    .unwrap();
    let analysis = analyze_project(dir.join("consumer.py")).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:#?}",
        analysis.diagnostics
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn dependency_interface_modules_satisfy_local_protocols() {
    let base = project_dir("dependency-module-protocol");
    let storage = configured_project(&base, "storage", "");
    fs::write(
        storage.join("src/storage/backend.pyi"),
        concat!(
            "limit: int\n",
            "def connect(path: str) -> int:\n",
            "    ...\n",
            "__all__ = [\"connect\", \"limit\"]\n",
        ),
    )
    .unwrap();
    let orchard = configured_project(
        &base,
        "orchard",
        "\n[dependencies]\nstorage = { path = \"../storage\" }\n",
    );
    fs::write(
        orchard.join("src/orchard/main.py"),
        concat!(
            "from typing import Callable, Protocol\n",
            "import storage.backend as backend\n",
            "class Backend(Protocol):\n",
            "    connect: Callable[[str], int]\n",
            "    limit: int\n",
            "checked: Backend = backend\n",
        ),
    )
    .unwrap();

    let config = load_project_config(&orchard).unwrap();
    let analysis = analyze_configured_project(&config, None).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:#?}",
        analysis.diagnostics
    );
    assert!(analysis
        .protocol_conformance(
            ProtocolSourceId::Module(ModuleId::new("storage.backend")),
            &DeclId::new(ModuleId::new("orchard.main"), "Backend"),
        )
        .is_some());
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn expanded_calls_cross_dependency_interfaces() {
    let base = project_dir("dependency-call-expansion");
    let service = configured_project(&base, "service", "");
    fs::write(
        service.join("src/service/api.pyi"),
        concat!(
            "from typing import NotRequired, TypedDict, Unpack\n",
            "class Options(TypedDict):\n",
            "    label: str\n",
            "    quiet: NotRequired[bool]\n",
            "def emit(prefix: str, count: int, **options: Unpack[Options]) -> int:\n",
            "    ...\n",
            "__all__ = [\"Options\", \"emit\"]\n",
        ),
    )
    .unwrap();
    let app = configured_project(
        &base,
        "app",
        "\n[dependencies]\nservice = { path = \"../service\" }\n",
    );
    fs::write(
        app.join("src/app/main.py"),
        concat!(
            "from service.api import Options, emit\n",
            "positional: tuple[str, int] = (\"item\", 2)\n",
            "options: Options = {\"label\": \"log\"}\n",
            "result: int = emit(*positional, **options)\n",
        ),
    )
    .unwrap();

    let config = load_project_config(&app).unwrap();
    let analysis = analyze_configured_project(&config, None).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:#?}",
        analysis.diagnostics
    );
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn recursive_aliases_keep_identity_through_dependency_reexports() {
    let base = project_dir("dependency-recursive-alias");
    let model = configured_project(&base, "model", "");
    fs::write(
        model.join("src/model/types.pyi"),
        concat!(
            "type Json = None | bool | int | str | list[Json] | dict[str, Json]\n",
            "type Tree[T] = T | tuple[Tree[T], Tree[T]]\n",
            "__all__ = [\"Json\", \"Tree\"]\n",
        ),
    )
    .unwrap();
    fs::write(
        model.join("src/model/__init__.py"),
        concat!(
            "from .types import Json as Json, Tree as Tree\n",
            "__all__ = [\"Json\", \"Tree\"]\n",
        ),
    )
    .unwrap();
    let app = configured_project(
        &base,
        "app",
        "\n[dependencies]\nmodel = { path = \"../model\" }\n",
    );
    fs::write(
        app.join("src/app/main.py"),
        concat!(
            "from model import Json, Tree\n",
            "payload: Json = {\"items\": [1, None, {\"ok\": True}]}\n",
            "tree: Tree[int] = (1, (2, 3))\n",
        ),
    )
    .unwrap();

    let config = load_project_config(&app).unwrap();
    let analysis = analyze_configured_project(&config, None).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:#?}",
        analysis.diagnostics
    );
    let reexport = analysis
        .module_interface(&ModuleId::new("model"))
        .unwrap()
        .export("Json")
        .unwrap();
    assert_eq!(
        reexport.declaration,
        Some(DeclId::new(ModuleId::new("model.types"), "Json"))
    );
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn paired_interfaces_compare_recursive_aliases_without_expansion() {
    let dir = project_dir("recursive-interface-contract");
    let declarations = concat!(
        "type Json = None | int | list[Json] | dict[str, Json]\n",
        "def normalize(value: Json) -> Json:\n",
    );
    fs::write(dir.join("service.pyi"), format!("{declarations}    ...\n")).unwrap();
    fs::write(
        dir.join("service.py"),
        format!("{declarations}    return value\n"),
    )
    .unwrap();
    fs::write(
        dir.join("consumer.py"),
        concat!(
            "from service import Json, normalize\n",
            "source: Json = [1, {\"next\": None}]\n",
            "result: Json = normalize(source)\n",
        ),
    )
    .unwrap();

    let analysis = analyze_project(&dir).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:#?}",
        analysis.diagnostics
    );
    assert_eq!(analysis.contract_mismatches().count(), 0);

    fs::write(
        dir.join("service.py"),
        concat!(
            "type Json = None | str | list[Json] | dict[str, Json]\n",
            "def normalize(value: Json) -> Json:\n",
            "    return value\n",
        ),
    )
    .unwrap();
    let mismatch = analyze_project(&dir).unwrap();
    assert!(mismatch.diagnostics.iter().any(|entry| {
        entry.path.ends_with("service.py")
            && entry.diagnostic.code.code() == "AP2010"
            && entry
                .diagnostic
                .message
                .contains("implementation export 'Json'")
    }));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn discriminant_places_cross_reexported_dependency_interfaces() {
    let base = project_dir("dependency-discriminant");
    let events = configured_project(&base, "events", "");
    fs::write(
        events.join("src/events/types.pyi"),
        concat!(
            "from typing import Literal, TypedDict\n",
            "type Json = None | str | list[Json]\n",
            "class Ready(TypedDict):\n",
            "    kind: Literal[\"ready\"]\n",
            "    value: Json\n",
            "class Failed(TypedDict):\n",
            "    kind: Literal[\"failed\"]\n",
            "    message: str\n",
            "type Result = Ready | Failed\n",
            "__all__ = [\"Json\", \"Ready\", \"Failed\", \"Result\"]\n",
        ),
    )
    .unwrap();
    fs::write(
        events.join("src/events/__init__.py"),
        concat!(
            "from .types import Json as Json, Ready as Ready, Failed as Failed, Result as Result\n",
            "__all__ = [\"Json\", \"Ready\", \"Failed\", \"Result\"]\n",
        ),
    )
    .unwrap();
    let app = configured_project(
        &base,
        "app",
        "\n[dependencies]\nevents = { path = \"../events\" }\n",
    );
    fs::write(
        app.join("src/app/main.py"),
        concat!(
            "from events import Json, Result\n",
            "def render(result: Result) -> str:\n",
            "    if result[\"kind\"] == \"ready\":\n",
            "        payload: Json = result[\"value\"]\n",
            "        return \"ready\"\n",
            "    return result[\"message\"]\n",
        ),
    )
    .unwrap();

    let config = load_project_config(&app).unwrap();
    let analysis = analyze_configured_project(&config, None).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:#?}",
        analysis.diagnostics
    );
    assert_eq!(
        analysis
            .module_interface(&ModuleId::new("events"))
            .unwrap()
            .export("Result")
            .unwrap()
            .declaration,
        Some(DeclId::new(ModuleId::new("events.types"), "Result"))
    );
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn file_request_checks_only_the_import_closure() {
    let dir = project_dir("file-scope");
    fs::write(
        dir.join("dependency.py"),
        "def value() -> int:\n    return \"wrong\"\n",
    )
    .unwrap();
    fs::write(
        dir.join("entry.py"),
        "from dependency import value\nanswer: int = value()\n",
    )
    .unwrap();
    fs::write(dir.join("unrelated.py"), "broken: int = \"wrong\"\n").unwrap();

    let entry = analyze_project(dir.join("entry.py")).unwrap();
    assert_eq!(
        entry
            .files
            .iter()
            .map(|file| file.module.as_str())
            .collect::<Vec<_>>(),
        vec!["dependency", "entry"]
    );
    assert!(entry
        .diagnostics
        .iter()
        .any(|diagnostic| diagnostic.path.ends_with("dependency.py")));
    assert!(!entry
        .diagnostics
        .iter()
        .any(|diagnostic| diagnostic.path.ends_with("unrelated.py")));

    let whole_directory = analyze_project(&dir).unwrap();
    assert!(whole_directory
        .diagnostics
        .iter()
        .any(|diagnostic| diagnostic.path.ends_with("unrelated.py")));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn import_cycles_reach_a_stable_interface() {
    let dir = project_dir("cycle");
    fs::write(
        dir.join("left.py"),
        concat!(
            "from right import right_value\n",
            "def left_value() -> int:\n",
            "    return right_value()\n",
        ),
    )
    .unwrap();
    fs::write(
        dir.join("right.py"),
        concat!(
            "from left import left_value\n",
            "def right_value() -> int:\n",
            "    return 1\n",
        ),
    )
    .unwrap();

    let analysis = analyze_project(dir.join("left.py")).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    assert_eq!(analysis.files.len(), 2);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn typed_dict_shapes_cross_module_interfaces() {
    let dir = project_dir("typed-dict");
    fs::write(
        dir.join("models.py"),
        concat!(
            "from typing import TypedDict\n",
            "class Movie(TypedDict):\n",
            "    name: str\n",
            "    year: int\n",
        ),
    )
    .unwrap();
    fs::write(
        dir.join("consumer.py"),
        concat!(
            "from models import Movie\n",
            "movie: Movie = {\"name\": \"Arrival\", \"year\": 2016}\n",
            "year: int = movie[\"year\"]\n",
        ),
    )
    .unwrap();

    let analysis = analyze_project(dir.join("consumer.py")).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn named_tuple_shapes_cross_module_interfaces() {
    let dir = project_dir("named-tuple");
    fs::write(
        dir.join("models.py"),
        concat!(
            "from typing import NamedTuple\n",
            "class Employee(NamedTuple):\n",
            "    name: str\n",
            "    employee_id: int\n",
            "    active: bool = True\n",
        ),
    )
    .unwrap();
    fs::write(
        dir.join("consumer.py"),
        concat!(
            "from models import Employee\n",
            "employee: Employee = Employee(\"Ada\", 7)\n",
            "name: str = employee.name\n",
            "identifier: int = employee[1]\n",
            "record: tuple[str, int, bool] = employee\n",
        ),
    )
    .unwrap();

    let analysis = analyze_project(dir.join("consumer.py")).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn dataclass_shapes_cross_module_interfaces() {
    let dir = project_dir("dataclass");
    fs::write(
        dir.join("models.py"),
        concat!(
            "from dataclasses import dataclass\n",
            "@dataclass\n",
            "class Employee:\n",
            "    name: str\n",
            "    employee_id: int\n",
            "    active: bool = True\n",
        ),
    )
    .unwrap();
    fs::write(
        dir.join("consumer.py"),
        concat!(
            "from models import Employee\n",
            "employee: Employee = Employee(\"Ada\", 7)\n",
            "employee.name = \"Augusta\"\n",
            "name: str = employee.name\n",
        ),
    )
    .unwrap();

    let analysis = analyze_project(dir.join("consumer.py")).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn enum_identities_members_and_aliases_cross_module_interfaces() {
    let dir = project_dir("enum");
    fs::write(
        dir.join("models.py"),
        concat!(
            "from enum import Enum\n",
            "from typing import Literal\n",
            "class Color(Enum):\n",
            "    RED = 1\n",
            "    CRIMSON = 1\n",
            "    GREEN = 2\n",
            "type Primary = Literal[Color.RED]\n",
            "def primary() -> Primary:\n",
            "    return Color.CRIMSON\n",
        ),
    )
    .unwrap();
    fs::write(
        dir.join("consumer.py"),
        concat!(
            "from typing import Literal\n",
            "from models import Color, Primary, primary\n",
            "red: Color = Color.RED\n",
            "alias: Primary = Color.CRIMSON\n",
            "called: Literal[Color.RED] = primary()\n",
            "def pick(color: Literal[Color.RED, Color.GREEN]) -> str:\n",
            "    if color == Color.RED:\n",
            "        return \"red\"\n",
            "    green: Literal[Color.GREEN] = color\n",
            "    return \"green\"\n",
        ),
    )
    .unwrap();

    let analysis = analyze_project(dir.join("consumer.py")).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn packages_relative_imports_and_aliases_share_identity() {
    let dir = project_dir("relative-identity");
    fs::create_dir_all(dir.join("geometry")).unwrap();
    fs::write(dir.join("geometry/__init__.py"), "root: int = 1\n").unwrap();
    fs::write(
        dir.join("geometry/point.py"),
        concat!(
            "class Point:\n",
            "    x: int\n",
            "    def __init__(self, x: int) -> None:\n",
            "        self.x = x\n",
        ),
    )
    .unwrap();
    fs::write(
        dir.join("geometry/factory.py"),
        concat!(
            "from .point import Point as Position\n",
            "def make() -> Position:\n",
            "    return Position(1)\n",
        ),
    )
    .unwrap();
    let consumer_source = concat!(
        "from geometry.point import Point\n",
        "from geometry.point import Point as Position\n",
        "from geometry.factory import make\n",
        "a: Point = Position(1)\n",
        "b: Position = make()\n",
    );
    fs::write(dir.join("consumer.py"), consumer_source).unwrap();

    let analysis = analyze_project(&dir).unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    assert!(analysis
        .files
        .iter()
        .any(|file| file.module == ModuleId::new("geometry")));
    assert!(analysis
        .files
        .iter()
        .any(|file| file.module == ModuleId::new("geometry.point")));
    let consumer = analysis
        .files
        .iter()
        .find(|file| file.module == ModuleId::new("consumer"))
        .unwrap();
    let offset = consumer_source.find("Position(1)").unwrap() as u32;
    assert_eq!(consumer.types.type_at(offset).unwrap().1.display(), "Point");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn same_leaf_names_from_different_modules_remain_distinct() {
    let dir = project_dir("qualified-collision");
    fs::create_dir_all(dir.join("billing")).unwrap();
    fs::create_dir_all(dir.join("inventory")).unwrap();
    fs::write(dir.join("billing/__init__.py"), "marker: int = 1\n").unwrap();
    fs::write(dir.join("inventory/__init__.py"), "marker: int = 1\n").unwrap();
    for package in ["billing", "inventory"] {
        fs::write(
            dir.join(package).join("models.py"),
            concat!(
                "class Record:\n",
                "    value: int\n",
                "    def __init__(self, value: int) -> None:\n",
                "        self.value = value\n",
            ),
        )
        .unwrap();
    }
    fs::write(
        dir.join("consumer.py"),
        concat!(
            "from billing.models import Record as BillingRecord\n",
            "from inventory.models import Record as InventoryRecord\n",
            "billing: BillingRecord = InventoryRecord(1)\n",
        ),
    )
    .unwrap();

    let analysis = analyze_project(dir.join("consumer.py")).unwrap();
    assert_eq!(
        analysis
            .diagnostics
            .iter()
            .map(|entry| entry.diagnostic.code.code())
            .collect::<Vec<_>>(),
        vec!["AP2010"]
    );
    let message = &analysis.diagnostics[0].diagnostic.message;
    assert!(message.contains("inventory.models::Record"), "{message}");
    assert!(message.contains("billing.models::Record"), "{message}");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn invalid_relative_imports_are_ap3002() {
    let dir = project_dir("relative-errors");
    fs::write(dir.join("top.py"), "from .thing import value\n").unwrap();
    fs::create_dir_all(dir.join("pkg")).unwrap();
    fs::write(dir.join("pkg/__init__.py"), "value: int = 1\n").unwrap();
    fs::write(dir.join("pkg/escape.py"), "from ..outside import value\n").unwrap();

    let analysis = analyze_project(&dir).unwrap();
    let relative_errors = analysis
        .diagnostics
        .iter()
        .filter(|entry| entry.diagnostic.code.code() == "AP3002")
        .count();
    assert_eq!(relative_errors, 2, "{:?}", analysis.diagnostics);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn source_root_option_preserves_package_identity_for_focused_checks() {
    let dir = project_dir("source-root");
    fs::create_dir_all(dir.join("pkg")).unwrap();
    fs::write(dir.join("pkg/__init__.py"), "value: int = 1\n").unwrap();
    fs::write(dir.join("pkg/dependency.py"), "value: int = 1\n").unwrap();
    fs::write(
        dir.join("pkg/entry.py"),
        "from .dependency import value\nanswer: int = value\n",
    )
    .unwrap();
    fs::write(dir.join("unrelated.py"), "broken: int = \"x\"\n").unwrap();

    let analysis = analyze_project_with(
        dir.join("pkg/entry.py"),
        &ProjectOptions {
            source_root: Some(dir.clone()),
            ..ProjectOptions::default()
        },
    )
    .unwrap();
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    assert_eq!(
        analysis
            .files
            .iter()
            .map(|file| file.module.as_str())
            .collect::<Vec<_>>(),
        vec!["pkg", "pkg.dependency", "pkg.entry"]
    );
    let inferred_root = analyze_project(dir.join("pkg/entry.py")).unwrap();
    assert!(
        inferred_root.diagnostics.is_empty(),
        "{:?}",
        inferred_root.diagnostics
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn duplicate_module_identity_and_missing_initializer_are_project_errors() {
    let duplicate = project_dir("duplicate-module");
    fs::write(duplicate.join("pkg.py"), "value: int = 1\n").unwrap();
    fs::create_dir_all(duplicate.join("pkg")).unwrap();
    fs::write(duplicate.join("pkg/__init__.py"), "value: int = 2\n").unwrap();
    let error = analyze_project(&duplicate).unwrap_err();
    assert!(error
        .to_string()
        .contains("duplicate canonical module 'pkg'"));
    fs::remove_dir_all(duplicate).unwrap();

    let missing = project_dir("missing-init");
    fs::create_dir_all(missing.join("namespace")).unwrap();
    fs::write(missing.join("namespace/item.py"), "value: int = 1\n").unwrap();
    let error = analyze_project_with(
        missing.join("namespace/item.py"),
        &ProjectOptions {
            source_root: Some(missing.clone()),
            ..ProjectOptions::default()
        },
    )
    .unwrap_err();
    assert!(error.to_string().contains("missing package initializer"));
    fs::remove_dir_all(missing).unwrap();
}

#[test]
fn acceptance_tracks_missing_verified_and_unverified_implementations() {
    let dir = project_dir("acceptance");
    let entry = dir.join("consumer.py");
    fs::write(&entry, "from service import fetch\nvalue: int = fetch()\n").unwrap();
    fs::write(dir.join("service.pyi"), "def fetch() -> int:\n    ...\n").unwrap();
    let missing = analyze_project(&entry).unwrap();
    assert_eq!(missing.acceptance(), Acceptance::CheckedWithAssumptions);
    let assumptions: Vec<_> = missing.assumptions().collect();
    assert_eq!(assumptions.len(), 1);
    assert_eq!(assumptions[0].module, ModuleId::new("service"));
    assert_eq!(assumptions[0].interface_path, dir.join("service.pyi"));
    assert_eq!(
        assumptions[0].reason,
        AssumptionReason::MissingImplementation
    );

    let disabled = ProjectOptions {
        verify_interfaces: false,
        ..ProjectOptions::default()
    };
    let missing_disabled = analyze_project_with(&entry, &disabled).unwrap();
    assert_eq!(
        missing_disabled.assumptions().next().unwrap().reason,
        AssumptionReason::MissingImplementation
    );

    fs::write(
        dir.join("service.py"),
        "def fetch() -> int:\n    return 1\n",
    )
    .unwrap();
    let checked = analyze_project(&entry).unwrap();
    assert_eq!(
        checked.acceptance(),
        Acceptance::Checked,
        "{:?}",
        checked.diagnostics
    );
    assert_eq!(checked.assumptions().count(), 0);
    let unverified = analyze_project_with(&entry, &disabled).unwrap();
    assert_eq!(unverified.acceptance(), Acceptance::CheckedWithAssumptions);
    assert_eq!(
        unverified.assumptions().next().unwrap().reason,
        AssumptionReason::InterfaceVerificationDisabled
    );

    fs::write(
        dir.join("service.py"),
        "def fetch() -> str:\n    return \"wrong\"\n",
    )
    .unwrap();
    let mismatch = analyze_project(&entry).unwrap();
    assert_eq!(mismatch.acceptance(), Acceptance::Rejected);
    assert_eq!(mismatch.contract_mismatches().count(), 1);
    assert_eq!(
        analyze_project_with(&entry, &disabled)
            .unwrap()
            .acceptance(),
        Acceptance::CheckedWithAssumptions
    );

    // Disabling contract comparison never disables implementation type checking.
    fs::write(
        dir.join("service.py"),
        "def fetch() -> int:\n    return \"wrong\"\n",
    )
    .unwrap();
    let invalid = analyze_project_with(&entry, &disabled).unwrap();
    assert_eq!(invalid.acceptance(), Acceptance::Rejected);
    assert_eq!(invalid.assumptions().count(), 1);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn focused_assumptions_follow_reexports_and_exclude_unused_modules() {
    let dir = project_dir("acceptance-reexport");
    let entry = dir.join("consumer.py");
    fs::write(&entry, "from facade import fetch\nvalue: int = fetch()\n").unwrap();
    fs::write(
        dir.join("facade.py"),
        "from service import fetch\n__all__ = [\"fetch\"]\n",
    )
    .unwrap();
    fs::write(dir.join("service.pyi"), "def fetch() -> int:\n    ...\n").unwrap();
    fs::write(dir.join("unused.pyi"), "def ignored() -> int:\n    ...\n").unwrap();
    let focused = analyze_project(&entry).unwrap();
    assert_eq!(focused.acceptance(), Acceptance::CheckedWithAssumptions);
    assert_eq!(
        focused
            .assumptions()
            .map(|a| a.module.as_str())
            .collect::<Vec<_>>(),
        vec!["service"]
    );
    assert_eq!(focused.interface_pairs().count(), 1);
    assert!(focused.module_interface(&ModuleId::new("unused")).is_none());
    let all = analyze_project(&dir).unwrap();
    assert_eq!(
        all.assumptions()
            .map(|a| a.module.as_str())
            .collect::<Vec<_>>(),
        vec!["service", "unused"]
    );

    fs::write(&entry, "value: int = 1\n").unwrap();
    let independent = analyze_project(&entry).unwrap();
    assert_eq!(independent.acceptance(), Acceptance::Checked);
    assert_eq!(independent.assumptions().count(), 0);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn implementation_private_dependencies_are_checked_and_reported() {
    let dir = project_dir("acceptance-private-import");
    let entry = dir.join("consumer.py");
    fs::write(&entry, "from service import fetch\nvalue: int = fetch()\n").unwrap();
    fs::write(dir.join("service.pyi"), "def fetch() -> int:\n    ...\n").unwrap();
    fs::write(
        dir.join("service.py"),
        "from backend import load\ndef fetch() -> int:\n    return load()\n",
    )
    .unwrap();
    fs::write(dir.join("backend.pyi"), "def load() -> int:\n    ...\n").unwrap();
    let conditional = analyze_project(&entry).unwrap();
    assert_eq!(
        conditional.acceptance(),
        Acceptance::CheckedWithAssumptions,
        "{:?}",
        conditional.diagnostics
    );
    assert_eq!(
        conditional
            .assumptions()
            .map(|a| a.module.as_str())
            .collect::<Vec<_>>(),
        vec!["backend"]
    );
    assert!(conditional
        .files
        .iter()
        .any(|f| f.path.ends_with("backend.pyi")));

    fs::write(
        dir.join("backend.py"),
        "def load() -> int:\n    return \"bad\"\n",
    )
    .unwrap();
    let rejected = analyze_project(&entry).unwrap();
    assert_eq!(rejected.acceptance(), Acceptance::Rejected);
    assert!(rejected
        .diagnostics
        .iter()
        .any(|d| d.path.ends_with("backend.py")));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn configured_acceptance_includes_transitive_dependency_assumptions() {
    let base = project_dir("acceptance-configured");
    let storage = configured_project(&base, "storage", "");
    fs::write(
        storage.join("src/storage/api.pyi"),
        "def load() -> int:\n    ...\n",
    )
    .unwrap();
    let service = configured_project(
        &base,
        "service",
        "\n[dependencies]\nstorage = { path = \"../storage\" }\n",
    );
    fs::write(
        service.join("src/service/api.pyi"),
        "def fetch() -> int:\n    ...\n",
    )
    .unwrap();
    fs::write(
        service.join("src/service/api.py"),
        "from storage.api import load\ndef fetch() -> int:\n    return load()\n",
    )
    .unwrap();
    let app = configured_project(
        &base,
        "app",
        "\n[dependencies]\nservice = { path = \"../service\" }\n",
    );
    let entry = app.join("src/app/main.py");
    fs::write(
        &entry,
        "from service.api import fetch\nvalue: int = fetch()\n",
    )
    .unwrap();
    let config = load_project_config(app.join("applepie.toml")).unwrap();
    let result = analyze_configured_project(&config, Some(&entry)).unwrap();
    assert_eq!(
        result.acceptance(),
        Acceptance::CheckedWithAssumptions,
        "{:?}",
        result.diagnostics
    );
    assert_eq!(
        result
            .assumptions()
            .map(|a| a.module.as_str())
            .collect::<Vec<_>>(),
        vec!["storage.api"]
    );
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn rejected_interfaces_and_mutated_diagnostics_cannot_report_checked() {
    let dir = project_dir("acceptance-diagnostics");
    let entry = dir.join("api.pyi");
    fs::write(&entry, "def fetch() -> int:\n    return 1\n").unwrap();
    let mut result = analyze_project(&entry).unwrap();
    assert_eq!(result.acceptance(), Acceptance::Rejected);
    assert_eq!(result.assumptions().count(), 1);
    // The public per-file diagnostics remain authoritative if a caller edits
    // the aggregate list. Acceptance is calculated, not a stale stored flag.
    result.diagnostics.clear();
    assert_eq!(result.acceptance(), Acceptance::Rejected);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn imported_package_initializers_contribute_assumptions_and_errors() {
    let dir = project_dir("acceptance-package-parent");
    let package = dir.join("service");
    fs::create_dir_all(&package).unwrap();
    fs::write(package.join("__init__.pyi"), "").unwrap();
    fs::write(package.join("api.py"), "value: int = 1\n").unwrap();
    let entry = dir.join("main.py");
    fs::write(
        &entry,
        "import service.api\nvalue: int = service.api.value\n",
    )
    .unwrap();
    let conditional = analyze_project(&entry).unwrap();
    assert_eq!(
        conditional.acceptance(),
        Acceptance::CheckedWithAssumptions,
        "{:?}",
        conditional.diagnostics
    );
    assert_eq!(
        conditional
            .assumptions()
            .map(|a| a.module.as_str())
            .collect::<Vec<_>>(),
        vec!["service"]
    );
    fs::write(package.join("__init__.py"), "value: int = \"bad\"\n").unwrap();
    let rejected = analyze_project(&entry).unwrap();
    assert_eq!(rejected.acceptance(), Acceptance::Rejected);
    assert!(rejected
        .diagnostics
        .iter()
        .any(|d| d.path.ends_with("__init__.py")));
    fs::remove_dir_all(dir).unwrap();
}

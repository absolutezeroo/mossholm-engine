//! `script_guest <wasi-sdk>`: builds `crates/game_script/guest/mossholm.wasm`, the Luau VM and
//! compiler with the bindings of `wit/mossholm.wit`, a component that asks its host for nothing
//! but that contract; then writes what it was built of beside it (`mossholm.inputs`), so that a
//! test can tell that it is stale without the C++ toolchain.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;

use anyhow::{Context as _, bail};
use wit_bindgen_core::Files;
use wit_bindgen_core::wit_parser::Resolve;
use wit_component::ComponentEncoder;

/// The folder of the guest, under the repository.
const GUEST: &str = "crates/game_script/guest";
/// The parts of Luau a guest that compiles and runs scripts needs.
const LUAU_PARTS: [&str; 5] = ["Common", "Ast", "Bytecode", "Compiler", "VM"];
/// What both languages are built with. Luau raises its errors as C++ exceptions, written in the
/// standard encoding of Wasm.
const FLAGS: [&str; 6] = [
    "--target=wasm32-wasip1",
    "-O2",
    "-fno-math-errno",
    "-mno-relaxed-simd",
    "-ffunction-sections",
    "-fdata-sections",
];
const CXX_FLAGS: [&str; 7] = [
    "-std=c++17",
    "-fwasm-exceptions",
    "-mllvm",
    "-wasm-use-legacy-eh=false",
    "-D_WASI_EMULATED_PROCESS_CLOCKS",
    "-DLUA_API=extern \"C\"",
    "-DLUACODE_API=extern \"C\"",
];

fn main() -> anyhow::Result<()> {
    let sdk = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .context("usage: script_guest <wasi-sdk folder>")?,
    );
    let tool = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = tool.join("../..").canonicalize()?;
    let guest = root.join(GUEST);
    let out = tool.join("target/guest");
    if out.exists() {
        fs::remove_dir_all(&out)?;
    }
    fs::create_dir_all(&out)?;

    let bindings = write_bindings(&root.join("wit/mossholm.wit"), &out)?;
    let luau = luau_sources(tool)?;
    let mut units: Vec<PathBuf> = Vec::new();
    for part in LUAU_PARTS {
        units.extend(files_with(&luau.join(part).join("src"), "cpp")?);
    }
    units.extend(files_with(&guest, "cpp")?);
    units.extend(files_with(&guest, "c")?);
    units.push(bindings);
    let mut includes = vec![out.clone(), luau.join("VM/src")];
    includes.extend(LUAU_PARTS.map(|part| luau.join(part).join("include")));
    let mut objects = compile(&sdk, &units, &includes, &out)?;
    objects.push(out.join("mod_component_type.o"));

    let core = out.join("core.wasm");
    run(Command::new(sdk.join("bin/clang++"))
        .args(FLAGS)
        .args(CXX_FLAGS)
        .args(["-mexec-model=reactor", "-lunwind", "-lwasi-emulated-process-clocks"])
        // 1 MiB of stack rather than 64 KiB, which Luau's parser and libraries outgrow; below
        // the data, so that running out of it traps.
        .args(["-Wl,-z,stack-size=1048576", "-Wl,--stack-first"])
        // `guest/no_wasi.c` defines the C library's system calls before the library does.
        .args(["-Wl,--gc-sections", "-Wl,--strip-debug", "-Wl,--allow-multiple-definition"])
        .args(&objects)
        .arg("-o")
        .arg(&core))?;
    let component = ComponentEncoder::default()
        .module(&fs::read(&core)?)?
        .validate(true)
        .encode()
        .context("the guest still asks its host for something the contract does not give")?;
    fs::write(guest.join("mossholm.wasm"), &component)?;
    fs::write(guest.join("mossholm.inputs"), inputs(&root)?)?;
    println!("wrote {GUEST}/mossholm.wasm, {} bytes", component.len());
    Ok(())
}

/// The C bindings of the contract, in `out`: the path of the one to compile.
fn write_bindings(wit: &Path, out: &Path) -> anyhow::Result<PathBuf> {
    let mut resolve = Resolve::default();
    let (package, _) = resolve.push_path(wit)?;
    let world = resolve.select_world(&[package], Some("mod"))?;
    let mut files = Files::default();
    wit_bindgen_c::Opts::default()
        .build()
        .generate(&mut resolve, world, &mut files)?;
    for (name, contents) in files.iter() {
        fs::write(out.join(name), contents)?;
    }
    Ok(out.join("mod.c"))
}

/// Where cargo put the Luau sources.
fn luau_sources(tool: &Path) -> anyhow::Result<PathBuf> {
    let output = Command::new(env!("CARGO"))
        .args(["metadata", "--format-version", "1", "--locked"])
        .arg("--manifest-path")
        .arg(tool.join("Cargo.toml"))
        .output()?;
    if !output.status.success() {
        bail!("cargo metadata: {}", String::from_utf8_lossy(&output.stderr));
    }
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    let manifest = metadata["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|package| package["name"] == "luau0-src")
        .and_then(|package| package["manifest_path"].as_str())
        .context("no luau0-src among the dependencies")?;
    Ok(Path::new(manifest).with_file_name("luau"))
}

/// The files of `folder` ending in `.extension`, sorted.
fn files_with(folder: &Path, extension: &str) -> anyhow::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).with_context(|| format!("reading {}", folder.display()))? {
        let path = entry?.path();
        if path.extension().is_some_and(|found| found == extension) {
            found.push(path);
        }
    }
    found.sort();
    Ok(found)
}

/// Compiles each of `units`, as many at once as there are cores: their objects.
fn compile(
    sdk: &Path,
    units: &[PathBuf],
    includes: &[PathBuf],
    out: &Path,
) -> anyhow::Result<Vec<PathBuf>> {
    let at_once = thread::available_parallelism().map_or(1, usize::from);
    let objects: Vec<PathBuf> = (0..units.len())
        .map(|index| out.join(format!("{index}.o")))
        .collect();
    for chunk in units
        .iter()
        .zip(&objects)
        .collect::<Vec<_>>()
        .chunks(at_once)
    {
        thread::scope(|scope| {
            let running: Vec<_> = chunk
                .iter()
                .map(|(unit, object)| {
                    scope.spawn(move || {
                        let c = unit.extension().is_some_and(|found| found == "c");
                        let mut command =
                            Command::new(sdk.join(if c { "bin/clang" } else { "bin/clang++" }));
                        command.args(FLAGS);
                        if !c {
                            command.args(CXX_FLAGS);
                        }
                        for include in includes {
                            command.arg("-I").arg(include);
                        }
                        run(command.arg("-c").arg(unit).arg("-o").arg(object))
                    })
                })
                .collect();
            running.into_iter().try_for_each(|thread| {
                thread
                    .join()
                    .map_err(|_| anyhow::anyhow!("a compilation thread died"))?
            })
        })?;
    }
    Ok(objects)
}

fn run(command: &mut Command) -> anyhow::Result<()> {
    let status = command
        .status()
        .with_context(|| format!("running {:?}", command.get_program()))?;
    if !status.success() {
        bail!("{command:?} failed");
    }
    Ok(())
}

/// One line per thing the guest is built of, the Luau release then each file and its hash, and
/// one for what was built of them.
fn inputs(root: &Path) -> anyhow::Result<String> {
    let guest = root.join(GUEST);
    let mut files = files_with(&guest, "cpp")?;
    files.extend(files_with(&guest, "c")?);
    files.extend(files_with(&guest, "h")?);
    files.sort();
    files.push(root.join("wit/mossholm.wit"));
    files.push(root.join("tools/script_guest/src/main.rs"));
    files.push(guest.join("mossholm.wasm"));
    let mut lines = "luau0-src 0.24.1+luau748\n".to_owned();
    for file in files {
        let name = file.strip_prefix(root)?.display().to_string();
        let mut contents = fs::read(&file)?;
        // Whatever the system writes at the end of a line of text.
        if file.extension().is_none_or(|found| found != "wasm") {
            contents.retain(|byte| *byte != b'\r');
        }
        let _ = writeln!(lines, "{} {name}", blake3::hash(&contents));
    }
    Ok(lines)
}

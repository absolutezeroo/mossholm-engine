//! The measures of `docs/specs/scripting.md`:
//! `spike_scripting m1 <core.wasm>` and `spike_scripting measure <component.wasm>`.

mod hooks;
mod m1;
mod measure;
mod native;
mod wasm;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    match (args.next().as_deref(), args.next()) {
        (Some("m1"), Some(path)) => m1::report(&path),
        (Some("measure"), Some(path)) => measure::report(&path),
        _ => anyhow::bail!("usage: spike_scripting m1 <core.wasm> | measure <component.wasm>"),
    }
}

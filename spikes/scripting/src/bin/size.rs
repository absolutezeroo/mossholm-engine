//! M9: what each choice adds to a binary. Built with no feature, `native`, then `wasm`.

fn main() -> anyhow::Result<()> {
    let argument = std::env::args().nth(1).unwrap_or_default();
    #[cfg(feature = "native")]
    {
        let lua = mlua::Lua::new();
        lua.load(argument.as_str())
            .exec()
            .map_err(|error| anyhow::anyhow!("{error}"))?;
    }
    #[cfg(feature = "wasm")]
    {
        let engine = wasmtime::Engine::default();
        let bytes = std::fs::read(&argument)?;
        wasmtime::component::Component::new(&engine, bytes)
            .map_err(|error| anyhow::anyhow!("{error:?}"))?;
    }
    println!("{}", argument.len());
    Ok(())
}

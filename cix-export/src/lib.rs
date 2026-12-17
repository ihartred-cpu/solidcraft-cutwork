//! The CIX export slot. All the work is `layflat_nest::cix::export`; this is only the wasm guest.

#[cfg(target_arch = "wasm32")]
mod guest {
    wit_bindgen::generate!({ path: "../wit", world: "exporter-plugin" });

    use craft::plugin::types::{FieldFailure, PluginError};

    struct LayflatCix;

    fn run(command: &str, args: serde_json::Value) -> Result<serde_json::Value, String> {
        let reply = craft::plugin::commands::run(command, &args.to_string()).map_err(|e| match e {
            PluginError::CommandFailed(f) => format!("{}: {}", f.command, f.reason),
            other => format!("{command}: {other:?}"),
        })?;
        serde_json::from_str(&reply).map_err(|e| format!("{command}: bad reply: {e}"))
    }

    impl exports::craft::plugin::formats_provider::Guest for LayflatCix {
        fn export_file(_slot: String, options: String) -> Result<Vec<u8>, PluginError> {
            let invalid = |reason: String| PluginError::InvalidInput(FieldFailure { field: "options".into(), reason });
            let options = serde_json::from_str(&options).map_err(|e| invalid(e.to_string()))?;
            layflat_nest::cix::export(&options, &mut run).map_err(invalid)
        }
    }

    export!(LayflatCix);
}

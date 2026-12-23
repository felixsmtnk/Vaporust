//! The examples a user can add with a button.

use std::path::Path;

macro_rules! examples {
    ($($id:literal)*) => {
        /// (folder, plugin.toml, main.rhai)
        pub(crate) const EXAMPLES: &[(&str, &str, &str)] =
            &[$(($id, include_str!(concat!("../examples/", $id, "/plugin.toml")), include_str!(concat!("../examples/", $id, "/main.rhai")))),*];
    };
}

examples!("friend-alerts" "backlog" "wishlist-sales" "widget-gallery");

/// Put the examples into `dir`; those already there are left alone, the user may have changed them.
pub fn install_examples(dir: &Path) -> std::io::Result<()> {
    for (id, manifest, script) in EXAMPLES {
        let folder = dir.join(id);
        if !folder.exists() {
            std::fs::create_dir_all(&folder)?;
            std::fs::write(folder.join("plugin.toml"), manifest)?;
            std::fs::write(folder.join("main.rhai"), script)?;
        }
    }
    Ok(())
}

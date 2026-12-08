use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::{fs, io};

use async_trait::async_trait;
use serde_json::Value;
use hive_terminal::shell::ShellType;

use super::{
    CliAgentPluginManager, PluginInstallError, PluginInstructionStep, PluginInstructions,
    compare_versions, run_cli_command_logged,
};
use crate::terminal::model::session::LocalCommandExecutor;

// Hive's own Gemini extension (see crate::agent_hooks), linked from the
// folder Hive writes at startup, so it updates with Hive.
const EXTENSION_NAME: &str = crate::agent_hooks::GEMINI_EXTENSION_NAME;
const MINIMUM_PLUGIN_VERSION: &str = crate::agent_hooks::GEMINI_EXTENSION_VERSION;

/// `gemini extensions link <Hive's extension folder> --consent`.
fn link_args() -> Vec<String> {
    vec![
        "extensions".to_owned(),
        "link".to_owned(),
        crate::agent_hooks::gemini_extension_dir()
            .display()
            .to_string(),
        "--consent".to_owned(),
    ]
}

pub(super) struct GeminiPluginManager {
    executor: LocalCommandExecutor,
    path_env_var: Option<String>,
}

impl GeminiPluginManager {
    pub(super) fn new(
        shell_path: Option<PathBuf>,
        shell_type: Option<ShellType>,
        path_env_var: Option<String>,
    ) -> Self {
        let shell_type = shell_type.unwrap_or(ShellType::Bash);
        Self {
            executor: LocalCommandExecutor::new(shell_path, shell_type),
            path_env_var,
        }
    }

    async fn run_logged(&self, args: &[&str], log: &mut String) -> Result<(), PluginInstallError> {
        let env_vars = self
            .path_env_var
            .as_deref()
            .map(|path| HashMap::from([("PATH".to_owned(), path.to_owned())]));
        run_cli_command_logged("gemini", args, &self.executor, env_vars, log).await
    }
}

#[async_trait]
impl CliAgentPluginManager for GeminiPluginManager {
    fn minimum_plugin_version(&self) -> &'static str {
        MINIMUM_PLUGIN_VERSION
    }

    fn can_auto_install(&self) -> bool {
        true
    }

    fn is_installed(&self) -> bool {
        let Ok(extensions_dir) = gemini_extensions_dir() else {
            return false;
        };
        check_installed(&extensions_dir)
    }

    fn needs_update(&self) -> bool {
        let Ok(extensions_dir) = gemini_extensions_dir() else {
            return false;
        };
        match installed_version(&extensions_dir) {
            Some(v) => compare_versions(&v, MINIMUM_PLUGIN_VERSION).is_lt(),
            // No version field means very old or malformed extension.
            None => check_installed(&extensions_dir),
        }
    }

    async fn install(&self) -> Result<(), PluginInstallError> {
        let mut log = String::new();
        let args = link_args();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        self.run_logged(&args, &mut log).await?;
        Ok(())
    }

    async fn update(&self) -> Result<(), PluginInstallError> {
        // A linked extension always reads Hive's current files; re-link in
        // case the user removed it or an old copy is in the way.
        let mut log = String::new();
        let _ = self
            .run_logged(&["extensions", "uninstall", EXTENSION_NAME], &mut log)
            .await;
        let args = link_args();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        self.run_logged(&args, &mut log).await?;

        // Sanity check: verify the on-disk version actually changed.
        let still_outdated = gemini_extensions_dir()
            .ok()
            .and_then(|dir| installed_version(&dir))
            .map(|v| compare_versions(&v, MINIMUM_PLUGIN_VERSION).is_lt())
            .unwrap_or(true);
        if still_outdated {
            log.push_str("Post-update version check: plugin is still outdated\n");
            return Err(PluginInstallError {
                message: "Plugin update did not take effect".to_owned(),
                log,
            });
        }
        Ok(())
    }

    fn install_success_message(&self) -> &'static str {
        "Hive plugin installed. Please restart Gemini CLI to activate."
    }

    fn update_success_message(&self) -> &'static str {
        "Hive plugin updated. Please restart Gemini CLI to activate."
    }

    fn install_instructions(&self) -> &'static PluginInstructions {
        &INSTALL_INSTRUCTIONS
    }

    fn update_instructions(&self) -> &'static PluginInstructions {
        &UPDATE_INSTRUCTIONS
    }
}

/// The link command with Hive's folder in it, made once and kept for the
/// app's lifetime (the instructions hold `&'static str`).
static LINK_COMMAND: LazyLock<&'static str> = LazyLock::new(|| {
    let path = crate::agent_hooks::gemini_extension_dir()
        .display()
        .to_string();
    Box::leak(
        format!(
            "gemini extensions link {} --consent",
            shell_words::quote(&path)
        )
        .into_boxed_str(),
    )
});

static INSTALL_STEPS: LazyLock<[PluginInstructionStep; 1]> = LazyLock::new(|| {
    [PluginInstructionStep {
        description: "Link Hive's status extension. It only reports status inside Hive terminals.",
        command: *LINK_COMMAND,
        executable: true,
        link: None,
    }]
});

static INSTALL_INSTRUCTIONS: LazyLock<PluginInstructions> = LazyLock::new(|| PluginInstructions {
    title: "Install Hive status extension for Gemini CLI",
    subtitle: "Run the following command, then restart Gemini CLI.",
    steps: &*INSTALL_STEPS,
    post_install_notes: &["Restart Gemini CLI to activate the extension."],
});

static UPDATE_INSTRUCTIONS: LazyLock<PluginInstructions> = LazyLock::new(|| PluginInstructions {
    title: "Update Hive status extension for Gemini CLI",
    subtitle: "Run the following command, then restart Gemini CLI.",
    steps: &*INSTALL_STEPS,
    post_install_notes: &["Restart Gemini CLI to activate the update."],
});

/// The manifest of Hive's extension: inside the extension folder for a
/// copied install, or in the source folder a linked install points to.
fn manifest(extensions_dir: &Path) -> Option<Value> {
    let ext_dir = extensions_dir.join(EXTENSION_NAME);
    let copied = ext_dir.join("gemini-extension.json");
    let path = if copied.exists() {
        copied
    } else {
        let install: Value = serde_json::from_str(
            &fs::read_to_string(ext_dir.join(".gemini-extension-install.json")).ok()?,
        )
        .ok()?;
        PathBuf::from(install.get("source")?.as_str()?).join("gemini-extension.json")
    };
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

fn check_installed(extensions_dir: &Path) -> bool {
    manifest(extensions_dir).is_some()
}

/// Reads the installed version string of Hive's extension, if present.
fn installed_version(extensions_dir: &Path) -> Option<String> {
    manifest(extensions_dir)?
        .get("version")?
        .as_str()
        .map(str::to_owned)
}

/// Returns the path to `~/.gemini/extensions`.
fn gemini_extensions_dir() -> io::Result<PathBuf> {
    dirs::home_dir()
        .map(|home| home.join(".gemini").join("extensions"))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "could not determine home directory",
            )
        })
}

#[cfg(test)]
#[path = "gemini_tests.rs"]
mod tests;

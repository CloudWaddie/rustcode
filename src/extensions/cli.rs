//! Handle extension operations before opening a window or connecting to a
//! running instance. File names remain native paths all the way to the reader.
use super::*;

#[derive(Clone, Debug)]
pub enum Action {
    Local(PathBuf),
    Registry(String),
    Uninstall(String),
    Locate(String),
    Update,
}
#[derive(Clone, Debug, Default)]
pub struct Commands {
    pub list: bool,
    pub show_versions: bool,
    pub force: bool,
    pub pre_release: bool,
    pub category: Option<String>,
    pub actions: Vec<Action>,
}
impl Commands {
    pub fn empty(&self) -> bool {
        !self.list && self.actions.is_empty()
    }
    pub fn run(&self) -> Result<(), String> {
        self.execute(&directory().ok_or("Extension directory unavailable.")?)
    }
    pub(super) fn execute(&self, root: &Path) -> Result<(), String> {
        for action in &self.actions {
            match action {
                Action::Local(package) => {
                    let local = install::local(root, package, self.force)?;
                    println!(
                        "Extension '{}' v{} was successfully installed.",
                        local.id,
                        local.version()
                    );
                }
                Action::Registry(spec) => {
                    let (id, version) = spec.rsplit_once('@').unwrap_or((
                        spec,
                        if self.pre_release {
                            "pre-release"
                        } else {
                            "latest"
                        },
                    ));
                    let local = registry::install(root, id, version, self.force)?;
                    println!(
                        "Extension '{}' v{} was successfully installed.",
                        local.id,
                        local.version()
                    );
                }
                Action::Uninstall(id) => {
                    install::uninstall(root, id)?;
                    println!("Extension '{id}' was successfully uninstalled.");
                }
                Action::Locate(id) => {
                    let local = scan(root)
                        .into_iter()
                        .find(|l| l.id.eq_ignore_ascii_case(id))
                        .ok_or_else(|| format!("Extension '{id}' is not installed."))?;
                    println!("{}", local.root.display());
                }
                Action::Update => {
                    let mut updated = 0;
                    let mut errors = Vec::new();
                    for item in scan(root).into_iter().filter(|l| l.registry) {
                        let update = registry::details(&item.id, "latest").and_then(|release| {
                            if Version::parse(&release.version).ok()
                                > Version::parse(item.version()).ok()
                            {
                                let local =
                                    registry::install(root, &item.id, &release.version, false)?;
                                println!("Updated '{}' to v{}.", local.id, local.version());
                                updated += 1;
                            }
                            Ok(())
                        });
                        if let Err(e) = update {
                            errors.push(format!("{}: {e}", item.id))
                        }
                    }
                    if !errors.is_empty() {
                        return Err(errors.join("\n"));
                    }
                    if updated == 0 {
                        println!("No extension updates available.");
                    }
                }
            }
        }
        if self.list {
            for item in scan(root) {
                if let Some(category) = &self.category
                    && !matches_category(&item.manifest["categories"], category)
                {
                    continue;
                }
                if self.show_versions {
                    println!("{}@{}", item.id, item.version());
                } else {
                    println!("{}", item.id);
                }
            }
        }
        Ok(())
    }
}

//! What Portlight never stops, in one place for every view: macOS services
//! and the container engines.
use crate::i18n::l;

/// macOS services and binaries stay protected; apps in /System/Applications
/// (Notes, Safari, Terminal…) can be quit like any other.
pub fn macos_service(path: &str) -> bool {
    (path.starts_with("/System/") && !path.contains("/Applications/"))
        || ["/usr/libexec/", "/usr/sbin/", "/sbin/"]
            .iter()
            .any(|prefix| path.starts_with(prefix))
}

/// Processes of container engines that publish container ports on the host:
/// Docker Desktop, OrbStack, Colima / Lima, Rancher Desktop. Compared without
/// case: the settings store program names in lower case.
const ENGINES: &[&str] = &[
    "com.docker",
    "docker",
    "orbstack",
    "limactl",
    "rancher desktop",
];

pub fn container_engine(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ENGINES.iter().any(|engine| name.starts_with(engine))
}

pub fn container_engine_reason() -> &'static str {
    l(
        "The container engine is protected. Stop the relevant container.",
        "Le moteur de conteneurs est protégé. Arrêtez le conteneur concerné.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_services() {
        assert!(macos_service(
            "/System/Library/CoreServices/Finder.app/Contents/MacOS/Finder"
        ));
        assert!(macos_service("/usr/libexec/trustd"));
        assert!(macos_service("/usr/sbin/cupsd"));
        assert!(macos_service("/sbin/launchd"));
        assert!(!macos_service(
            "/System/Applications/Notes.app/Contents/MacOS/Notes"
        ));
        assert!(!macos_service("/System/Volumes/Preboot/Cryptexes/App/System/Applications/Safari.app/Contents/MacOS/Safari"));
        assert!(!macos_service("/usr/bin/ssh"));
    }

    #[test]
    fn container_engines() {
        for engine in [
            "com.docker.backend",
            "OrbStack Helper",
            "limactl",
            "Rancher Desktop",
            "orbstack",
            "Docker Desktop",
        ] {
            assert!(container_engine(engine), "{engine}");
        }
        assert!(!container_engine("node"));
    }
}

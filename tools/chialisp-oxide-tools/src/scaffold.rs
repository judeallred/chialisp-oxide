//! `cargo chialisp-oxide new`: write a small ordinary Cargo puzzle library.
use anyhow::{Context, Result, bail, ensure};
use std::path::{Path, PathBuf};

pub const REPOSITORY: &str = "https://github.com/judeallred/chialisp-oxide";
const SOURCE_REVISION: &str = env!("CHIALISP_OXIDE_SOURCE_REVISION");
const SOURCE_SDK: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../crates/chialisp-oxide");

const USAGE: &str = "\
WIP prototype — not ready for use. Never fund a puzzle built with it.

cargo chialisp-oxide new PATH [--name PACKAGE] [--sdk-path DIR | --sdk-rev COMMIT]

Creates an ordinary Cargo library at PATH containing one annotated puzzle, a
native test and the pinned toolchain file. PATH must not exist yet.

  --name PACKAGE   Cargo package name; defaults to the directory name.
  --sdk-path DIR   Depend on the `crates/chialisp-oxide` directory of a checkout.
  --sdk-rev COMMIT Depend on the public Git repository at this full commit.

Without either SDK option the dependency matches how this command was built:
a Git install pins its own commit, a local checkout uses that checkout's path.";

/// Where the generated manifest finds the unpublished SDK.
#[derive(Debug, PartialEq, Eq)]
pub enum Sdk {
    Path(PathBuf),
    Git(String),
}

impl Sdk {
    /// A launcher installed with `cargo install --git` is compiled inside
    /// Cargo's own checkout, which later disappears or changes. Pin its commit.
    fn default_for(source_sdk: &Path, revision: &str) -> Result<Self> {
        let installed_from_git = source_sdk
            .components()
            .any(|part| part.as_os_str() == "checkouts")
            && source_sdk
                .components()
                .any(|part| part.as_os_str() == "git");
        if installed_from_git && !revision.is_empty() {
            return Ok(Self::Git(revision.to_owned()));
        }
        if let Ok(path) = source_sdk.canonicalize()
            && path.join("Cargo.toml").is_file()
        {
            return Ok(Self::Path(path));
        }
        if !revision.is_empty() {
            return Ok(Self::Git(revision.to_owned()));
        }
        bail!("cannot locate the chialisp-oxide SDK; pass --sdk-path DIR or --sdk-rev COMMIT")
    }

    fn dependency(&self) -> Result<String> {
        Ok(match self {
            Self::Path(path) => format!(
                "chialisp-oxide = {{ path = {} }}",
                toml_string(path.to_str().context("SDK path must be UTF-8")?)
            ),
            Self::Git(revision) => {
                format!("chialisp-oxide = {{ git = \"{REPOSITORY}\", rev = \"{revision}\" }}")
            }
        })
    }
}

fn toml_string(value: &str) -> String {
    // JSON string escaping is a valid TOML basic string for these paths.
    serde_json::to_string(value).expect("serialize string")
}

fn valid_package_name(name: &str) -> bool {
    let mut characters = name.chars();
    characters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic())
        && characters.all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        && name.len() <= 64
}

const LIBRARY: &str = r#"//! WIP prototype output. Never fund this teaching puzzle with real coins.
//!
//! A coin locked by `pay` holds exactly 1,000 mojos. Anyone may spend it, but
//! only to pay `RECIPIENT` at most `PAYMENT_CAP`; the remainder becomes the fee.
//! The solution is attacker-controlled: every limit must be checked here.

use chialisp_oxide::{
    Amount, AssertMyAmount, CreateCoin, PuzzleHash, assert_my_amount, create_coin,
};

const COIN_AMOUNT: Amount = Amount::from_mojos(1_000);
const PAYMENT_CAP: Amount = Amount::from_mojos(600);
/// A fixed teaching destination that nobody controls. Replace it deliberately.
const RECIPIENT: PuzzleHash = PuzzleHash([0x42; 32]);

pub type PaymentConditions = (AssertMyAmount, CreateCoin);

#[chialisp_oxide::puzzle]
pub fn pay(amount: Amount) -> PaymentConditions {
    assert!(amount.is_at_most(PAYMENT_CAP));
    (
        assert_my_amount(COIN_AMOUNT),
        create_coin(RECIPIENT, amount),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pays_the_requested_amount_up_to_the_cap() {
        let (assertion, payment) = pay(Amount::from_mojos(600));
        assert_eq!(assertion.1.mojos(), 1_000);
        assert_eq!(payment.1.0, [0x42; 32]);
        assert_eq!(payment.2.mojos(), 600);
    }

    #[test]
    fn rejects_an_amount_above_the_cap() {
        assert!(std::panic::catch_unwind(|| pay(Amount::from_mojos(601))).is_err());
    }
}
"#;

fn readme(name: &str) -> String {
    format!(
        "# {name}\n\n\
        A puzzle library for the chialisp-oxide **WIP prototype**. Not ready for use:\n\
        never fund a puzzle built with it.\n\n\
        ```sh\n\
        cargo test                                         # native Rust tests\n\
        cargo chialisp-oxide run                           # list the compiled exports\n\
        cargo chialisp-oxide run pay --solution '(101)'    # execute in the CLVM\n\
        cargo chialisp-oxide run pay --solution '(601)'    # above the cap: rejected\n\
        cargo chialisp-oxide spend pay --solution '(101)'  # spend a simulator coin\n\
        ```\n\n\
        `cargo test` checks ordinary Rust. `cargo chialisp-oxide` additionally checks\n\
        that the annotated functions stay inside the supported CLVM subset.\n\
        Documentation: <https://judeallred.github.io/chialisp-oxide/>\n"
    )
}

pub fn create(path: &Path, name: Option<&str>, sdk: &Sdk) -> Result<String> {
    ensure!(
        !path.exists(),
        "{} already exists; choose a new directory",
        path.display()
    );
    let name = match name {
        Some(name) => name.to_owned(),
        None => path
            .file_name()
            .and_then(|name| name.to_str())
            .context("PATH needs a UTF-8 final directory name")?
            .to_owned(),
    };
    ensure!(
        valid_package_name(&name),
        "`{name}` is not a usable package name; pass --name with letters, digits, `-` or `_`"
    );
    let manifest = format!(
        "[package]\n\
        name = \"{name}\"\n\
        version = \"0.1.0\"\n\
        edition = \"2024\"\n\
        publish = false\n\n\
        # Keeps this package independent of any enclosing Cargo workspace.\n\
        [workspace]\n\n\
        [dependencies]\n\
        # Unpublished WIP prototype; pinned exactly.\n\
        {}\n",
        sdk.dependency()?
    );
    std::fs::create_dir_all(path.join("src"))
        .with_context(|| format!("create {}", path.display()))?;
    for (file, contents) in [
        ("Cargo.toml", manifest.as_str()),
        (
            "rust-toolchain.toml",
            include_str!("../../../rust-toolchain.toml"),
        ),
        (".gitignore", "/target/\n"),
        ("README.md", readme(&name).as_str()),
        ("src/lib.rs", LIBRARY),
    ] {
        std::fs::write(path.join(file), contents)
            .with_context(|| format!("write {}", path.join(file).display()))?;
    }
    Ok(name)
}

pub fn main(args: &[String]) -> Result<()> {
    let mut path = None;
    let mut name = None;
    let mut sdk = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            "--name" => name = Some(args.next().context("--name needs a package name")?),
            "--sdk-path" => {
                ensure!(sdk.is_none(), "choose one SDK source");
                let directory = PathBuf::from(args.next().context("--sdk-path needs a path")?);
                let directory = directory
                    .canonicalize()
                    .with_context(|| format!("locate SDK at {}", directory.display()))?;
                ensure!(
                    directory.join("Cargo.toml").is_file(),
                    "--sdk-path must name the crates/chialisp-oxide directory of a checkout"
                );
                sdk = Some(Sdk::Path(directory));
            }
            "--sdk-rev" => {
                ensure!(sdk.is_none(), "choose one SDK source");
                let revision = args.next().context("--sdk-rev needs a commit")?;
                ensure!(
                    revision.len() == 40 && revision.bytes().all(|byte| byte.is_ascii_hexdigit()),
                    "--sdk-rev needs a full 40-character commit hash"
                );
                sdk = Some(Sdk::Git(revision.to_ascii_lowercase()));
            }
            value if !value.starts_with('-') && path.is_none() => path = Some(PathBuf::from(value)),
            other => bail!("unexpected argument `{other}`\n\n{USAGE}"),
        }
    }
    let Some(path) = path else {
        println!("{USAGE}");
        return Ok(());
    };
    let sdk = match sdk {
        Some(sdk) => sdk,
        None => Sdk::default_for(Path::new(SOURCE_SDK), SOURCE_REVISION)?,
    };
    let name = create(&path, name.map(String::as_str), &sdk)?;
    println!(
        "Created puzzle package `{name}` at {} (WIP prototype — never fund its puzzles).\n\n\
        Next:\n  cd {}\n  cargo test\n  cargo chialisp-oxide run pay --solution '(101)'\n  \
        cargo chialisp-oxide spend pay --solution '(101)'",
        path.display(),
        path.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_installs_pin_their_commit_and_checkouts_use_their_path() {
        let revision = "0123456789abcdef0123456789abcdef01234567";
        let cargo_checkout = Path::new(
            "/home/u/.cargo/git/checkouts/chialisp-oxide-1a2b/0123456/crates/x/../chialisp-oxide",
        );
        assert_eq!(
            Sdk::default_for(cargo_checkout, revision).unwrap(),
            Sdk::Git(revision.into())
        );
        let local = Path::new(SOURCE_SDK);
        assert_eq!(
            Sdk::default_for(local, revision).unwrap(),
            Sdk::Path(local.canonicalize().unwrap())
        );
        assert!(Sdk::default_for(Path::new("/nonexistent/sdk"), "").is_err());
    }

    #[test]
    fn package_names_are_checked_before_anything_is_written() {
        assert!(valid_package_name("my-puzzle_2"));
        for name in ["", "2fast", "has space", "quote\"", "é"] {
            assert!(!valid_package_name(name), "{name}");
        }
        let scratch = std::env::temp_dir().join(format!("oxide-new-{}", std::process::id()));
        let target = scratch.join("bad name");
        assert!(create(&target, None, &Sdk::Git("0".repeat(40))).is_err());
        assert!(!target.exists());
    }
}

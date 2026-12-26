//! The arguments of the smoke suite, and the base address that it asks.
//!
//! ```text
//! base_url:https://backend3.microshift.verseghy-gimnazium.net
//! media_base_url:https://backend.microshift.verseghy-gimnazium.net/storage
//! report:/tmp/smoke-1
//! ```
//!
//! **All three are typed by the operator.** The task runs in a backend3 pod,
//! whose configuration describes that pod's own server, so nothing of it may
//! decide which server is checked or what a right answer looks like:
//!
//! - `base_url` names the server ([`ServerAddress`]). It is a scheme, a host
//!   and perhaps a port. The suite adds the paths itself, so a path is
//!   refused, and a user name, a password, a query or a fragment too.
//! - `media_base_url` is what every address of a file must start with
//!   (public-api.md §2.3). It is not read from the answers, because a server
//!   that sends the wrong base in every answer would then agree with itself,
//!   and not from the settings, because they are the ones that a wrong
//!   server would have used.
//! - `report` is a new or an empty directory, so that a run never mixes its
//!   report with another's.
//!
//! A refusal never shows a password or a query, which an address can hold by
//! mistake. Two refusals show a part of what was typed: that of a scheme other
//! than `http` and `https` names it, and that of an address in another
//! spelling, such as an upper-case host, says how to write it. The second one
//! comes after the refusals of a user name, a password and a query.

use std::{
    collections::BTreeMap,
    fmt,
    path::{Component, Path, PathBuf},
};

use url::Url;

use crate::domain::{
    base_url::{BaseUrl, BaseUrlError},
    task_arguments::repeated_key,
};

/// The argument that names the server.
pub const BASE_URL: &str = "base_url";

/// The argument that names the base of every address of a file.
pub const MEDIA_BASE_URL: &str = "media_base_url";

/// The argument that names the report directory.
pub const REPORT: &str = "report";

/// Every argument, in the order of the usage line.
const ARGUMENTS: [&str; 3] = [BASE_URL, MEDIA_BASE_URL, REPORT];

/// How the task is called.
pub const USAGE: &str = "backend3-cli task smoke_public_api base_url:<http(s)://host[:port]> \
                         media_base_url:<http(s)://host/storage> report:<new or empty directory>";

/// Why a text is no [`ServerAddress`]. No message holds a password or a query
/// (the module documentation says which hold a part of the text).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ServerAddressError {
    /// No absolute `http` or `https` address, or one with a part that no
    /// server address has.
    #[error(transparent)]
    Base(#[from] BaseUrlError),
    /// An address with a path.
    #[error(
        "has a path; give the scheme, the host and perhaps the port alone, because the suite \
         adds /api/v1 itself"
    )]
    Path,
}

/// The scheme, host and port of the server that a run checks.
///
/// Built only by [`Self::parse`], so it never holds a user name, a password
/// or a path, and it can be printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerAddress(BaseUrl);

impl ServerAddress {
    /// Reads the value of [`BASE_URL`].
    ///
    /// - `text`: the address, with or without one slash after the host.
    ///
    /// # Errors
    ///
    /// [`ServerAddressError::Base`] for a text that is no canonical `http`
    /// or `https` address or that has a user name, a password, a query or a
    /// fragment, and [`ServerAddressError::Path`] for one with a path.
    pub fn parse(text: &str) -> Result<Self, ServerAddressError> {
        let base = BaseUrl::parse(text.strip_suffix('/').unwrap_or(text))?;
        // `BaseUrl` holds only texts that this parser takes.
        let url = Url::parse(base.as_str()).map_err(|_| BaseUrlError::NotAbsolute)?;
        if url.path() != "/" {
            return Err(ServerAddressError::Path);
        }
        Ok(Self(base))
    }

    /// The address without a trailing slash, in front of which every path of
    /// a request goes.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Display for ServerAddress {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// An argument that the task refuses. The text says what to fix.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ArgumentError {
    /// A key that the task does not have.
    #[error(
        "Refusing to run task `smoke_public_api`: it takes no argument {name:?}; its arguments \
         are `base_url`, `media_base_url` and `report`. Usage: {USAGE}. Nothing was requested."
    )]
    Unknown {
        /// The refused key.
        name: String,
    },
    /// An argument given more than once.
    #[error(
        "Refusing to run task `smoke_public_api`: the argument `{name}` is given more than \
         once; give it once. Usage: {USAGE}. Nothing was requested."
    )]
    Repeated {
        /// The repeated key.
        name: &'static str,
    },
    /// An argument that is missing or empty.
    #[error(
        "Refusing to run task `smoke_public_api`: the argument `{name}` is missing. Usage: \
         {USAGE}. Nothing was requested."
    )]
    Missing {
        /// The missing key.
        name: &'static str,
    },
    /// A [`BASE_URL`] that is no server address.
    #[error(
        "Refusing to run task `smoke_public_api`: the argument `base_url` {0}. Usage: {USAGE}. \
         Nothing was requested."
    )]
    BaseUrl(ServerAddressError),
    /// A [`MEDIA_BASE_URL`] that no address of a file can start with.
    #[error(
        "Refusing to run task `smoke_public_api`: the argument `media_base_url` {0}; it is the \
         server's `media.public_base_url` (public-api.md §2.3). Usage: {USAGE}. Nothing was \
         requested."
    )]
    MediaBaseUrl(BaseUrlError),
    /// A [`REPORT`] that is not absolute or climbs with `..`, so that which
    /// directory it names would depend on where the command runs.
    #[error(
        "Refusing to run task `smoke_public_api`: the argument `report` must be an absolute \
         path without `..` components. Usage: {USAGE}. Nothing was requested."
    )]
    ReportPath,
}

/// The checked arguments of one run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmokeOptions {
    /// The server to check.
    pub server: ServerAddress,
    /// What every address of a file in an answer starts with.
    pub media_base: BaseUrl,
    /// The report directory, absolute.
    pub report: PathBuf,
}

impl SmokeOptions {
    /// Reads the task's arguments.
    ///
    /// - `given`: the arguments by key, as Loco reads them (`Vars::cli`).
    /// - `typed`: the arguments as they were typed (`Vars::args`), which show
    ///   a key that was given twice.
    ///
    /// # Errors
    ///
    /// The first problem, in the order: an unknown key, a repeated one, a
    /// missing or empty one, then the values in the order of the usage line.
    pub fn from_arguments(
        given: &BTreeMap<String, String>,
        typed: &[String],
    ) -> Result<Self, ArgumentError> {
        if let Some(name) = given.keys().find(|key| !ARGUMENTS.contains(&key.as_str())) {
            return Err(ArgumentError::Unknown { name: name.clone() });
        }
        if let Some(name) = repeated_key(&ARGUMENTS, typed) {
            return Err(ArgumentError::Repeated { name });
        }
        let value = |name: &'static str| match given.get(name) {
            Some(value) if !value.is_empty() => Ok(value),
            _ => Err(ArgumentError::Missing { name }),
        };
        let (base_url, media_base_url, report) =
            (value(BASE_URL)?, value(MEDIA_BASE_URL)?, value(REPORT)?);
        let report = PathBuf::from(report);
        let options = Self {
            server: ServerAddress::parse(base_url).map_err(ArgumentError::BaseUrl)?,
            media_base: BaseUrl::parse(media_base_url).map_err(ArgumentError::MediaBaseUrl)?,
            report,
        };
        if !is_plain_absolute(&options.report) {
            return Err(ArgumentError::ReportPath);
        }
        Ok(options)
    }
}

/// Whether `path` is absolute and has no `..` component.
fn is_plain_absolute(path: &Path) -> bool {
    path.is_absolute()
        && path
            .components()
            .all(|component| matches!(component, Component::RootDir | Component::Normal(_)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// The arguments of `typed`, as Loco reads them.
    fn read(typed: &[&str]) -> Result<SmokeOptions, ArgumentError> {
        let typed: Vec<String> = typed.iter().map(|&text| text.to_owned()).collect();
        let given = typed
            .iter()
            .filter_map(|token| token.split_once(':'))
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .collect();
        SmokeOptions::from_arguments(&given, &typed)
    }

    const MEDIA: &str = "media_base_url:https://media.example.org/storage";

    #[test]
    fn the_three_arguments_are_read() {
        let options = read(&[
            "base_url:https://api.example.org/",
            MEDIA,
            "report:/tmp/run",
        ])
        .expect("good arguments");
        assert_eq!(options.server.to_string(), "https://api.example.org");
        assert_eq!(
            options.media_base.as_str(),
            "https://media.example.org/storage"
        );
        assert_eq!(options.report, PathBuf::from("/tmp/run"));
    }

    #[test]
    fn unknown_repeated_and_missing_arguments_are_refused_by_name() {
        let base = "base_url:http://localhost:5150";
        let refused = |typed: &[&str]| read(typed).expect_err("refused");
        assert_eq!(
            refused(&[base, MEDIA, "report:/r", "token:x"]),
            ArgumentError::Unknown {
                name: "token".to_owned()
            }
        );
        assert_eq!(
            refused(&[base, base, MEDIA, "report:/r"]),
            ArgumentError::Repeated { name: BASE_URL }
        );
        for (typed, name) in [
            (vec![MEDIA, "report:/r"], BASE_URL),
            (vec![base, "report:/r"], MEDIA_BASE_URL),
            (vec![base, MEDIA], REPORT),
            (vec![base, MEDIA, "report:"], REPORT),
        ] {
            assert_eq!(refused(&typed), ArgumentError::Missing { name });
        }
        for path in ["report:run", "report:/tmp/../etc"] {
            assert_eq!(refused(&[base, MEDIA, path]), ArgumentError::ReportPath);
        }
        assert!(matches!(
            refused(&[
                base,
                "media_base_url:https://m.example/storage/",
                "report:/r"
            ]),
            ArgumentError::MediaBaseUrl(BaseUrlError::TrailingSlash)
        ));
    }

    #[test]
    fn a_server_address_is_a_scheme_a_host_and_perhaps_a_port() {
        for text in [
            "http://localhost:5150",
            "https://api.example.org",
            "https://api.example.org/",
            "http://127.0.0.1:8080",
            "https://[::1]:8443",
        ] {
            let address = ServerAddress::parse(text).expect(text);
            assert_eq!(address.as_str(), text.trim_end_matches('/'));
        }
        for text in [
            "https://api.example.org/api/v1",
            "https://api.example.org//",
            "https://api.example.org/x/",
        ] {
            assert!(ServerAddress::parse(text).is_err(), "{text}");
        }
        for (text, error) in [
            ("", BaseUrlError::Empty),
            ("api.example.org", BaseUrlError::NotAbsolute),
            ("https://", BaseUrlError::NotAbsolute),
            ("ftp://api.example.org", BaseUrlError::Scheme("ftp".into())),
            ("https://a:b@api.example.org", BaseUrlError::Credentials),
            ("https://a@api.example.org", BaseUrlError::Credentials),
            ("https://api.example.org?x=1", BaseUrlError::QueryOrFragment),
            ("https://api.example.org#x", BaseUrlError::QueryOrFragment),
        ] {
            assert_eq!(
                ServerAddress::parse(text),
                Err(ServerAddressError::Base(error)),
                "{text}"
            );
        }
    }

    proptest! {
        #[test]
        fn a_refusal_never_shows_a_password_or_a_query(
            secret in "[a-z]{12}",
            path in "[a-z]{12}",
            host in prop::sample::select(vec!["api.example.org", "API.example.org"]),
        ) {
            for text in [
                format!("https://user:{secret}@{host}"),
                format!("https://user:{secret}@{host}/{path}"),
                format!("https://{secret}@{host}"),
                format!("user:{secret}@{host}"),
                format!("https://{host}/{path}?key={secret}"),
                format!("https://{host}?{secret}"),
                format!("https://{host}/{path}#{secret}"),
                format!("https://{host}/{path}"),
            ] {
                for typed in [
                    [&*format!("base_url:{text}"), MEDIA, "report:/r"],
                    // The same rules hold for the other address, which may
                    // have a path.
                    ["base_url:http://localhost", &format!("media_base_url:{text}/"), "report:/r"],
                ] {
                    let message = read(&typed).expect_err("refused").to_string();
                    prop_assert!(!message.contains(&secret), "{message}");
                }
            }
            // An address in another spelling is shown, as it should be
            // written; one in the right spelling never is.
            let typed = format!("base_url:https://{host}/{path}");
            let message = read(&[&typed, MEDIA, "report:/r"]).expect_err("refused").to_string();
            let shown = message.contains(&format!("write it as https://api.example.org/{path}"));
            prop_assert_eq!(shown, host != "api.example.org", "{}", message);
            prop_assert_eq!(message.contains(&path), shown, "{}", message);
        }

        #[test]
        fn any_text_gives_an_address_without_a_path_or_a_refusal(text in "\\PC{0,40}") {
            if let Ok(address) = ServerAddress::parse(&text) {
                let url = Url::parse(address.as_str()).expect("an address");
                prop_assert_eq!(url.path(), "/");
                prop_assert!(url.username().is_empty() && url.password().is_none());
                prop_assert!(!address.as_str().ends_with('/'));
            }
        }
    }
}

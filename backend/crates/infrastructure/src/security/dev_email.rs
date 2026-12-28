//! Writes emails to files, for development only (P3-D9, OQ-101).
//!
//! This module is part of the program only with the feature `dev-email`. The build script and
//! the check below both refuse that feature in a release build.

use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use application::ports::{CodeEmail, EmailSender, EmailSenderError, IdGenerator};
use async_trait::async_trait;
use domain::CodePurpose;
use tokio::task::spawn_blocking;

#[cfg(not(debug_assertions))]
compile_error!("the feature `dev-email` must never be part of a release build");

/// The first line of every file. CI searches the release program for it.
const MARKER: &str = "bullion-development-email";

/// Puts each email into a new file. On Linux and macOS, only the current user can read it; on
/// Windows, whoever can read the folder. Nothing is sent, and nothing is logged: a log can be
/// copied to places where a code does not belong.
pub struct DevFileEmailSender {
    folder: PathBuf,
    ids: Arc<dyn IdGenerator>,
}

impl DevFileEmailSender {
    /// Creates the folder if necessary. Git must ignore it.
    pub fn new(folder: &Path, ids: Arc<dyn IdGenerator>) -> io::Result<Self> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(folder)?;
        Ok(Self {
            folder: folder.to_owned(),
            ids,
        })
    }
}

#[async_trait]
impl EmailSender for DevFileEmailSender {
    async fn send_code(&self, email: &CodeEmail) -> Result<(), EmailSenderError> {
        let purpose = match email.purpose {
            CodePurpose::VerifyEmail => "verify the email address",
            CodePurpose::ResetPassword => "reset the password",
        };
        let (to, code) = (email.to.original(), email.code.reveal());
        let text = format!("{MARKER}\nTo: {to}\nPurpose: {purpose}\nCode: {code}\n");
        // The names sort by time.
        let path = self.folder.join(format!("{}.txt", self.ids.new_id()));
        let written = spawn_blocking(move || write_new(&path, &text)).await;
        written
            .map_err(|_| EmailSenderError)?
            .map_err(|_| EmailSenderError)
    }
}

fn write_new(path: &Path, text: &str) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(text.as_bytes())
}

#[cfg(test)]
mod tests {
    use application::test_support::fakes::SequentialIds;
    use domain::{EmailAddress, EmailCode};

    use super::*;

    #[tokio::test]
    async fn every_email_is_a_new_file() {
        let name = format!("bullion-dev-email-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let sender = |folder: &Path| {
            DevFileEmailSender::new(folder, Arc::new(SequentialIds::new(1))).unwrap()
        };
        let email = CodeEmail {
            to: EmailAddress::parse("Asha@example.com").unwrap(),
            purpose: CodePurpose::VerifyEmail,
            code: EmailCode::parse("004711").unwrap(),
        };
        let first = sender(&folder);
        first.send_code(&email).await.unwrap();
        first.send_code(&email).await.unwrap();
        // The same IDs again: an existing file is never replaced.
        assert!(sender(&folder).send_code(&email).await.is_err());
        let files = fs::read_dir(&folder).unwrap();
        let mut files: Vec<_> = files.map(|file| file.unwrap().path()).collect();
        files.sort();
        assert_eq!(files.len(), 2);
        assert_eq!(
            fs::read_to_string(&files[0]).unwrap(),
            "bullion-development-email\nTo: Asha@example.com\n\
             Purpose: verify the email address\nCode: 004711\n"
        );
        #[cfg(unix)]
        for (path, mode) in [(&folder, 0o700), (&files[0], 0o600)] {
            let found =
                std::os::unix::fs::PermissionsExt::mode(&fs::metadata(path).unwrap().permissions());
            assert_eq!(found & 0o777, mode);
        }
        for file in &files {
            fs::remove_file(file).unwrap();
        }
        fs::remove_dir(&folder).unwrap();
        let without_folder = first.send_code(&email).await;
        assert!(without_folder.is_err());
    }
}

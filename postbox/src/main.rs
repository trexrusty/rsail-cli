use std::env;
use std::error::Error;

use postbox::Options;

const HELP: &str = "\
Postbox catches email sent through the Resend API and shows it in a local inbox.

Usage: postbox

Environment:
  POSTBOX_HOST  Address to listen on (default 127.0.0.1)
  POSTBOX_PORT  Port to listen on (default 8026)
  POSTBOX_DB    Where to keep the emails (default ~/.local/share/postbox/postbox.sqlite)";

fn main() -> Result<(), Box<dyn Error + Send + Sync>> {
    match env::args().nth(1).as_deref() {
        None => {}
        Some("-h" | "--help") => {
            println!("{HELP}");
            return Ok(());
        }
        Some(other) => return Err(format!("unexpected argument `{other}`; try `postbox --help`").into()),
    }

    postbox::run(Options::from_env()?, |url| {
        println!("Postbox is ready at {url}");
        println!("Send to it with RESEND_BASE_URL={url}");
    })
}

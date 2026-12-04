use std::{net::SocketAddr, path::PathBuf, thread};

use anyhow::{Context, Result, ensure};
use chatoid::{
    identity::{Identity, Role, pack},
    transport,
};

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let root = PathBuf::from(
        args.next()
            .context("Kullanım: chatoid-directory VERI_KLASORU [IPv6]:PORT")?,
    );
    let bind: SocketAddr = args
        .next()
        .context("IPv6 adresi ve port gerekli")?
        .to_str()
        .context("Geçersiz adres")?
        .parse()?;
    ensure!(args.next().is_none(), "Beklenmeyen parametre");
    let key = root.join("directory.identity");
    ensure!(
        !root.join("host.sqlite3").exists() || key.is_file(),
        "OID dizini için ayrı bir veri klasörü seç"
    );
    let identity = if key.exists() {
        Identity::load(&key, Role::Agent, None)?
    } else {
        let identity = Identity::generate(Role::Agent, "oid_directory", "ChatOid OID Dizini")?;
        identity.save(&key, None)?;
        identity
    };
    let directory = transport::start_directory(&root, bind, &identity)?;
    println!("{}", pack("directory", &directory.address)?);
    loop {
        thread::park();
    }
}

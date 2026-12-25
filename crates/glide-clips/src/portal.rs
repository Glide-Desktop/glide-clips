use std::collections::HashMap;

use zbus::{OwnedObjectPath, Variant};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";

pub fn open_with(uri: &str) -> zbus::Result<()> {
    let connection = glide_bus::Connection::session()?;
    let proxy = glide_bus::Proxy::new(&connection, PORTAL, PATH, "org.freedesktop.portal.OpenURI")?;
    let mut options: HashMap<&str, Variant<'_>> = HashMap::new();
    options.insert("ask", Variant::from(true));
    let _: OwnedObjectPath = proxy.call("OpenURI", &("", uri, options))?;
    Ok(())
}

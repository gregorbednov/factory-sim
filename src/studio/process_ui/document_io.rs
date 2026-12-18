#[cfg(not(target_arch = "wasm32"))]
pub(super) fn save(bytes: &[u8], filename: &str, _: &str, title: &str) -> anyhow::Result<bool> {
    let extension = std::path::Path::new(filename)
        .extension()
        .and_then(|extension| extension.to_str());
    let mut dialog = rfd::FileDialog::new()
        .set_title(title)
        .set_file_name(filename);
    if let Some(extension) = extension {
        dialog = dialog.add_filter(extension.to_uppercase(), &[extension]);
    }
    let Some(path) = dialog.save_file() else {
        return Ok(false);
    };
    let path = extension.map_or_else(|| path.clone(), |extension| path.with_extension(extension));
    crate::project::save_bytes(&path, bytes)?;
    Ok(true)
}

#[cfg(target_arch = "wasm32")]
pub(super) fn save(bytes: &[u8], filename: &str, mime: &str, _: &str) -> anyhow::Result<bool> {
    use anyhow::{Context, anyhow};
    use wasm_bindgen::{JsCast, closure::Closure};
    use web_sys::{Blob, BlobPropertyBag, HtmlAnchorElement, Url};

    let window = web_sys::window().context("browser window is unavailable")?;
    let document = window
        .document()
        .context("browser document is unavailable")?;
    let options = BlobPropertyBag::new();
    options.set_type(mime);
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
    let blob = Blob::new_with_u8_array_sequence_and_options(&parts, &options)
        .map_err(|error| anyhow!("{error:?}"))?;
    let link = document
        .create_element("a")
        .map_err(|error| anyhow!("{error:?}"))?
        .dyn_into::<HtmlAnchorElement>()
        .map_err(|_| anyhow!("browser download control unavailable"))?;
    let url = Url::create_object_url_with_blob(&blob).map_err(|error| anyhow!("{error:?}"))?;
    link.set_href(&url);
    link.set_download(filename);
    link.click();
    let url_to_revoke = url.clone();
    let revoke = Closure::once_into_js(move || {
        let _ = Url::revoke_object_url(&url_to_revoke);
    });
    if window
        .set_timeout_with_callback_and_timeout_and_arguments_0(revoke.unchecked_ref(), 1000)
        .is_err()
    {
        let _ = Url::revoke_object_url(&url);
    }
    Ok(true)
}

use crate::project::attachment::{Attachment, MAX_ATTACHMENT_BYTES};

pub(super) fn pick(
    title: &str,
    receive: impl FnOnce(anyhow::Result<Option<Attachment>>) + 'static,
) -> anyhow::Result<()> {
    pick_format(title, &["pdf", "dwg", "dxf", "xlsx", "docx", "ods", "odt", "csv", "txt"], "fsa-package-file", receive)
}

pub(super) fn pick_dxf(
    title: &str,
    receive: impl FnOnce(anyhow::Result<Option<Attachment>>) + 'static,
) -> anyhow::Result<()> {
    pick_format(title, &["dxf"], "fsa-dxf-file", receive)
}

pub(super) fn pick_original(
    title: &str,
    receive: impl FnOnce(anyhow::Result<Option<Attachment>>) + 'static,
) -> anyhow::Result<()> {
    pick_format(
        title, &["pdf", "dwg", "dxf", "xlsx", "docx", "ods", "odt", "csv", "txt", "sig", "p7s"],
        "fsa-original-file", receive,
    )
}

pub(super) fn pick_position_index(
    title: &str,
    receive: impl FnOnce(anyhow::Result<Option<Attachment>>) + 'static,
) -> anyhow::Result<()> {
    pick_format(title, &["csv"], "fsa-position-index-file", receive)
}

pub(super) fn pick_wiring_index(
    title: &str,
    receive: impl FnOnce(anyhow::Result<Option<Attachment>>) + 'static,
) -> anyhow::Result<()> {
    pick_format(title, &["csv"], "fsa-wiring-index-file", receive)
}

#[cfg(not(target_arch = "wasm32"))]
fn pick_format(
    title: &str,
    extensions: &[&str],
    _: &str,
    receive: impl FnOnce(anyhow::Result<Option<Attachment>>) + 'static,
) -> anyhow::Result<()> {
    use anyhow::Context;
    use std::io::Read;
    let dialog = rfd::FileDialog::new().set_title(title).add_filter("Documents", extensions);
    receive((|| {
        let Some(path) = dialog.pick_file() else {
            return Ok(None);
        };
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .context("invalid attachment filename")?;
        let mut bytes = Vec::new();
        std::fs::File::open(&path)?
            .take(MAX_ATTACHMENT_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        Ok(Some(Attachment::new(name.to_owned(), bytes)?))
    })());
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn pick_format(
    _: &str,
    extensions: &[&str],
    id: &str,
    receive: impl FnOnce(anyhow::Result<Option<Attachment>>) + 'static,
) -> anyhow::Result<()> {
    use anyhow::{Context, anyhow, ensure};
    use wasm_bindgen::{JsCast, closure::Closure};
    use wasm_bindgen_futures::{JsFuture, spawn_local};
    use web_sys::HtmlInputElement;

    let document = web_sys::window()
        .and_then(|window| window.document())
        .context("browser document is unavailable")?;
    let input = document
        .create_element("input")
        .map_err(|error| anyhow!("{error:?}"))?
        .dyn_into::<HtmlInputElement>()
        .map_err(|_| anyhow!("browser file control unavailable"))?;
    input.set_type("file");
    input.set_accept(&extensions.iter().map(|extension| format!(".{extension}")).collect::<Vec<_>>().join(","));
    input.set_id(id);
    input.set_hidden(true);
    document
        .body()
        .context("browser body unavailable")?
        .append_child(&input)
        .map_err(|error| anyhow!("{error:?}"))?;
    let active_input = input.clone();
    let completed = Closure::once_into_js(move || {
        let file = active_input.files().and_then(|files| files.get(0));
        active_input.set_onchange(None);
        active_input.set_oncancel(None);
        active_input.remove();
        spawn_local(async move {
            let result = async {
                let Some(file) = file else { return Ok(None) };
                ensure!(
                    file.size() <= MAX_ATTACHMENT_BYTES as f64,
                    "automation attachment exceeds 20 MiB"
                );
                let buffer = JsFuture::from(file.array_buffer())
                    .await
                    .map_err(|error| anyhow!("{error:?}"))?;
                Ok(Some(Attachment::new(
                    file.name(),
                    js_sys::Uint8Array::new(&buffer).to_vec(),
                )?))
            }
            .await;
            receive(result);
        });
    });
    input.set_onchange(Some(completed.unchecked_ref()));
    input.set_oncancel(Some(completed.unchecked_ref()));
    input.click();
    Ok(())
}

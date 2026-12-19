//! Embeds the scope's page, every file in `page/dist`, which `npm run build`
//! in `page/` writes.

fn main() -> Result<(), hapto_build::Error> {
    hapto_build::embed_page()
}

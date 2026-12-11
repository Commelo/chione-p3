//! Grava no executável o ícone e quem fez o app. A versão vem do
//! `Cargo.toml`.

fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    println!("cargo:rerun-if-changed=../../assets/icone.ico");
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("../../assets/icone.ico")
        .set("CompanyName", "COMMELO LLC")
        .set("FileDescription", "Chione P3 Display: ferramenta de diagnóstico")
        .set("ProductName", "Chione P3 Display by Commelo (não oficial)")
        .set("LegalCopyright", "Copyright (c) 2026 Rodrigo Pereyra Fossey");
    resource.compile().expect("não foi possível gravar o ícone e as propriedades do executável");
}

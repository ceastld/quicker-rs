fn main() {
    if env!("CARGO_PKG_NAME") == "quicker-windows" {
        println!("cargo:rerun-if-changed=../../assets");
        std::env::set_current_dir("../..").expect("找不到公共 Windows 资源目录");
    } else {
        println!("cargo:rerun-if-changed=assets");
    }
    embed_resource::compile("assets/app.rc", embed_resource::NONE)
        .manifest_required()
        .expect("请安装 Windows SDK 的资源编译器");
}

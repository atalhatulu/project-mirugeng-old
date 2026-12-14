use std::env;
use std::path::PathBuf;
use std::process::Command;

fn compile_shader(manifest_dir: &PathBuf, out_dir: &PathBuf, name: &str) {
    let shader_src = manifest_dir.join("../../shaders").join(name);
    let shader_spv = out_dir.join(format!("{name}.spv"));

    println!("cargo:rerun-if-changed={}", shader_src.display());

    let status = Command::new("glslc")
        .args([
            "--target-env=vulkan1.3",
            "-O",
            shader_src.to_str().expect("Gecersiz shader yolu"),
            "-o",
            shader_spv.to_str().expect("Gecersiz cikti yolu"),
        ])
        .status()
        .expect("glslc calistirilamadi");

    assert!(status.success(), "Shader derleme basarisiz: {name}");
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());

    for shader in ["island.vert", "island.frag", "sky.vert", "sky.frag"] {
        compile_shader(&manifest_dir, &out_dir, shader);
    }
}

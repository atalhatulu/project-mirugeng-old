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
        .expect("glslc calistirilamadi (sistemde glslc kurulu mu?)");

    assert!(
        status.success(),
        "Shader derleme basarisiz: {}",
        shader_src.display()
    );
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());

    for shader in [
        "voxel_mesh.vert",
        "voxel_mesh.frag",
        "sky_hud.vert",
        "sky_hud.frag",
        "shadow_depth.vert",
        "volumetric_clouds.frag",
        "flora.vert",
        "flora.frag",
        "flora_shadow.vert",
        "weather.vert",
        "weather.frag",
        "hiz_build.comp",
        "chunk_cull.comp",
        "bloom.comp",
        "ssr_ssgi.comp",
    ] {
        compile_shader(&manifest_dir, &out_dir, shader);
    }
}

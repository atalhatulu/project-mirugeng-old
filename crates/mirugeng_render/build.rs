use std::env;
use std::path::PathBuf;
use std::process::Command;

fn compile_shader_ex(
    manifest_dir: &PathBuf,
    out_dir: &PathBuf,
    src_name: &str,
    out_name: &str,
    defines: &[&str],
) {
    let shader_src = manifest_dir.join("../../shaders").join(src_name);
    let shader_spv = out_dir.join(out_name);

    println!("cargo:rerun-if-changed={}", shader_src.display());

    let mut cmd = Command::new("glslc");
    cmd.args(["--target-env=vulkan1.3", "-O"]);
    for d in defines {
        cmd.arg(d);
    }
    let status = cmd
        .args([
            shader_src.to_str().expect("Gecersiz shader yolu"),
            "-o",
            shader_spv.to_str().expect("Gecersiz cikti yolu"),
        ])
        .status()
        .expect("glslc calistirilamadi (sistemde glslc kurulu mu?)");

    assert!(
        status.success(),
        "Shader derleme basarisiz: {} ({out_name})",
        shader_src.display()
    );
}

fn compile_shader(manifest_dir: &PathBuf, out_dir: &PathBuf, name: &str) {
    compile_shader_ex(manifest_dir, out_dir, name, &format!("{name}.spv"), &[]);
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    for common_hdr in ["common_atmo.glsl", "voxel_common.glsl", "water_surface.glsl", "mirror_ssr.glsl"] {
        println!(
            "cargo:rerun-if-changed={}",
            manifest_dir.join("../../shaders").join(common_hdr).display()
        );
    }

    // Opak arazi: Early-Z tam donanım testi için discard'sız varyant, env-cube için yansımasız varyant, LOD fade/ayna için discard'lı varyant
    compile_shader_ex(
        &manifest_dir,
        &out_dir,
        "voxel_mesh.frag",
        "voxel_mesh_earlyz.frag.spv",
        &["-DWATER_PASS=0", "-DALLOW_DISCARD=0"],
    );
    compile_shader_ex(
        &manifest_dir,
        &out_dir,
        "voxel_mesh.frag",
        "voxel_mesh_envcube.frag.spv",
        &["-DWATER_PASS=0", "-DALLOW_DISCARD=0", "-DSKIP_REFLECTION=1"],
    );
    compile_shader_ex(
        &manifest_dir,
        &out_dir,
        "voxel_mesh.frag",
        "voxel_mesh.frag.spv",
        &["-DWATER_PASS=0", "-DALLOW_DISCARD=1"],
    );
    compile_shader_ex(
        &manifest_dir,
        &out_dir,
        "voxel_mesh.frag",
        "water_mesh.frag.spv",
        &["-DWATER_PASS=1", "-DALLOW_DISCARD=1"],
    );

    for shader in [
        "voxel_mesh.vert",
        "sky_hud.vert",
        "sky.frag",
        "hud.frag",
        "shadow_depth.vert",
        "volumetric_clouds.frag",
        "flora.vert",
        "flora.frag",
        "flora_shadow.vert",
        "weather.vert",
        "weather.frag",
        "gtao.frag",
        "post_process.frag",
        "hiz_build.comp",
        "chunk_cull.comp",
        "gi_propagate.comp",
        "path_trace.comp",
        "pt_denoise.comp",
        "volumetric_fog.comp",
        "planar_refl_voxel.vert",
        "planar_refl_flora.vert",
        "planar_refl.frag",
    ] {
        compile_shader(&manifest_dir, &out_dir, shader);
    }
}

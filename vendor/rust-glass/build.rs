fn main() {
    println!("cargo:rustc-check-cfg=cfg(glass_dxbc, glass_wgpu)");
    let windows = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
    if !windows || std::env::var_os("CARGO_FEATURE_WGPU").is_some() {
        println!("cargo:rustc-cfg=glass_wgpu");
    }
    #[cfg(windows)]
    if windows {
        compile();
        compile_11();
        println!("cargo:rustc-cfg=glass_dxbc");
    }
}

#[cfg(windows)]
fn compile() {
    use naga::back::hlsl;
    use naga::valid::{Capabilities, ValidationFlags, Validator};
    use std::{env, fs, path::PathBuf};
    use windows::Win32::Graphics::Direct3D::Fxc::D3DCOMPILE_ENABLE_STRICTNESS;
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let read = |name: &str| {
        let path = format!("src/gpu/{name}.wgsl");
        println!("cargo:rerun-if-changed={path}");
        fs::read_to_string(path).unwrap()
    };
    let common = read("common");
    // The HAL numbers read-only descriptors consecutively across groups,
    // inserting a sampler index buffer after group zero. Uniform and writable
    // registers have separate counters. These are the four layouts in Renderer.
    for (name, groups, sampler_index, first_instance) in [
        ("shape", &["brsr", "rr", "r"][..], 2, 1),
        ("glass", &["brsrr", "r"][..], 3, 1),
        ("blur", &["rs"][..], 1, 0),
        ("stats", &["rwrsb"][..], 2, 1),
    ] {
        let mut src = read(name);
        if matches!(name, "shape" | "glass") {
            src = format!("{common}\n{src}");
        }
        let module = naga::front::wgsl::parse_str(&src).unwrap();
        let info = Validator::new(ValidationFlags::all(), Capabilities::default()).validate(&module).unwrap();
        let target = |register| hlsl::BindTarget { register, ..Default::default() };
        let mut options = hlsl::Options {
            fake_missing_bindings: false,
            special_constants_binding: Some(target(first_instance)),
            ..Default::default()
        };
        options.sampler_heap_target.comparison_samplers = target(2048);
        options.sampler_buffer_binding_map.insert(hlsl::SamplerIndexBufferKey { group: 0 }, target(sampler_index));
        let mut srv = 0;
        for (group, bindings) in groups.iter().enumerate() {
            for (binding, kind) in bindings.bytes().enumerate() {
                let register = match kind {
                    b'r' => {
                        let n = srv;
                        srv += 1;
                        n
                    }
                    b'b' | b'w' | b's' => 0,
                    _ => unreachable!(),
                };
                options
                    .binding_map
                    .insert(naga::ResourceBinding { group: group as u32, binding: binding as u32 }, target(register));
            }
            if group == 0 {
                assert_eq!(srv, sampler_index);
                srv += 1;
            }
        }
        for ep in &module.entry_points {
            let profile = match ep.stage {
                naga::ShaderStage::Vertex => c"vs_5_1",
                naga::ShaderStage::Fragment => c"ps_5_1",
                naga::ShaderStage::Compute => c"cs_5_1",
                _ => unreachable!(),
            };
            let pipeline = hlsl::PipelineOptions { entry_point: Some((ep.stage, ep.name.clone())) };
            let mut source = String::new();
            let mut writer = hlsl::Writer::new(&mut source, &options, &pipeline);
            let reflection = writer.write(&module, &info, None).unwrap();
            let entry = reflection.entry_point_names.into_iter().next().unwrap().unwrap();
            let code = fxc(&source, &entry, profile, D3DCOMPILE_ENABLE_STRICTNESS);
            fs::write(out.join(format!("{name}-{}.dxbc", ep.name)), code).unwrap();
        }
    }
}

#[cfg(windows)]
fn fxc(source: &str, entry: &str, profile: &std::ffi::CStr, flags: u32) -> Vec<u8> {
    use windows::{Win32::Graphics::Direct3D::Fxc::D3DCompile, core::PCSTR};
    let name = std::ffi::CString::new(entry).unwrap();
    let (mut code, mut error) = (None, None);
    // The source and C strings remain alive through the synchronous compile.
    unsafe {
        let result = D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            PCSTR::null(),
            None,
            None,
            PCSTR(name.as_ptr().cast()),
            PCSTR(profile.as_ptr().cast()),
            flags,
            0,
            &mut code,
            Some(&mut error),
        );
        if let Err(e) = result {
            if let Some(msg) = error {
                let bytes = std::slice::from_raw_parts(msg.GetBufferPointer().cast(), msg.GetBufferSize());
                panic!("{entry}: {}\n{source}", String::from_utf8_lossy(bytes));
            }
            panic!("{e}");
        }
        let blob = code.unwrap();
        std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()).to_vec()
    }
}

/// The same shaders for Direct3D 11, whose shader model knows neither spaces nor sampler heaps. Every resource has its
/// own register in all of them, so that a frame binds most of them once. `gpu/d3d11.rs` has the same numbers.
#[cfg(windows)]
fn compile_11() {
    use naga::back::hlsl;
    use naga::valid::{Capabilities, ValidationFlags, Validator};
    use std::{env, fs, path::PathBuf};
    use windows::Win32::Graphics::Direct3D::Fxc::{D3DCOMPILE_ENABLE_STRICTNESS, D3DCOMPILE_OPTIMIZATION_LEVEL3};
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let read = |name: &str| fs::read_to_string(format!("src/gpu/{name}.wgsl")).unwrap();
    // Registers by group and binding.
    for (name, groups) in [
        ("shape", &[&[0, 0, 0, 1][..], &[2, 3], &[4]][..]),
        ("glass", &[&[0, 0, 0, 5, 6][..], &[7]][..]),
        ("blur", &[&[8, 0][..]][..]),
        ("stats", &[&[0, 0, 1, 0, 0][..]][..]),
    ] {
        let mut src = read(name);
        if matches!(name, "shape" | "glass") {
            src = format!("{}\n{src}", read("common"));
        }
        // SV_InstanceID starts at zero for every draw here. A vertex buffer that counts does not.
        src = src.replace("@builtin(instance_index)", "@location(0)");
        let module = naga::front::wgsl::parse_str(&src).unwrap();
        let info = Validator::new(ValidationFlags::all(), Capabilities::default()).validate(&module).unwrap();
        let mut options = hlsl::Options {
            shader_model: hlsl::ShaderModel::V5_0,
            fake_missing_bindings: false,
            // All indices come from the renderer, and Direct3D 11 reads zeros past the end of a buffer.
            restrict_indexing: false,
            force_loop_bounding: false,
            ..Default::default()
        };
        options.sampler_buffer_binding_map.insert(hlsl::SamplerIndexBufferKey { group: 0 }, Default::default());
        for (group, registers) in groups.iter().enumerate() {
            for (binding, &register) in registers.iter().enumerate() {
                options.binding_map.insert(
                    naga::ResourceBinding { group: group as u32, binding: binding as u32 },
                    hlsl::BindTarget { register, ..Default::default() },
                );
            }
        }
        for ep in &module.entry_points {
            let profile = match ep.stage {
                naga::ShaderStage::Vertex => c"vs_5_0",
                naga::ShaderStage::Fragment => c"ps_5_0",
                naga::ShaderStage::Compute => c"cs_5_0",
                _ => unreachable!(),
            };
            let pipeline = hlsl::PipelineOptions { entry_point: Some((ep.stage, ep.name.clone())) };
            let mut source = String::new();
            let mut writer = hlsl::Writer::new(&mut source, &options, &pipeline);
            let reflection = writer.write(&module, &info, None).unwrap();
            let entry = reflection.entry_point_names.into_iter().next().unwrap().unwrap();
            // One sampler does for everything.
            let source: String = source
                .lines()
                .filter(|l| !l.contains("[2048]") && !l.contains("SamplerIndexArray :"))
                .map(|l| match l.strip_prefix("static const SamplerState ").and_then(|l| l.split_once(" = ")) {
                    Some((sampler, _)) => format!("SamplerState {sampler} : register(s0);\n"),
                    None => format!("{l}\n"),
                })
                .collect();
            assert!(!source.contains("nagaSamplerHeap"), "{source}");
            fs::write(out.join(format!("{name}-{}-11.hlsl", ep.name)), &source).unwrap();
            let code = fxc(&source, &entry, profile, D3DCOMPILE_ENABLE_STRICTNESS | D3DCOMPILE_OPTIMIZATION_LEVEL3);
            fs::write(out.join(format!("{name}-{}-11.dxbc", ep.name)), code).unwrap();
        }
    }
}

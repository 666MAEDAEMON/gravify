//! Release-only measurements. The external sampler acknowledges each checkpoint
//! after reading process private bytes, working set and WDDM Total Committed.
use super::*;
use crate::prelude::*;
use winit::platform::windows::EventLoopBuilderExtWindows;

thread_local! {
    static RESTORING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Bytes the device uses and holds, once it is done with everything.
fn drained(gpu: &Gpu) -> Option<(u64, u64)> {
    gpu.flush();
    assert!(gpu.wait());
    gpu.reserved()
}

pub(crate) fn sample(name: &str, usage: Option<(u64, u64)>) {
    if RESTORING.get() {
        return;
    }
    let (used, reserved) = usage.unwrap_or((0, 0));
    if std::env::var_os("GLASS_HEAPS").is_some() {
        heap_sample(name);
    }
    println!("SAMPLE {name} {used} {reserved}");
    if std::env::var_os("GLASS_SAMPLE").is_some() {
        std::io::stdout().flush().unwrap();
        std::io::stdin().read_line(&mut String::new()).unwrap();
    }
}

#[test]
#[ignore = "needs an isolated Windows desktop and a hardware adapter"]
fn window_memory() {
    isolated_desktop(|| { measure(); Ok(()) }).unwrap();
}

#[allow(deprecated)]
fn measure() {
    let start_first = Instant::now();
    let profile = std::env::var_os("GLASS_PROFILE").is_some();
    RESTORING.set(profile);
    sample("base", None);
    let mut ctx = Context::new();
    sample("fonts", None);
    if let Some(dir) = std::env::var_os("GLASS_FONTS").filter(|d| !d.is_empty()) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|ext| ext == "ttf") {
                if std::env::var("GLASS_HINT").as_deref() == Ok("copied") {
                    ctx.text.add_font(std::fs::read(path).unwrap());
                } else {
                    ctx.text.add_font_file(path).unwrap();
                }
            }
        }
        ctx.text.sans = "Spotify Mix UI".into();
    }
    sample("custom", None);
    let el = EventLoop::<HostEvent>::with_user_event().with_any_thread(true).build().unwrap();
    let large = std::env::var_os("GLASS_1440").is_some();
    let (width, height) = if large { (2560, 1440) } else { (1296, 839) };
    let window = Arc::new(
        el.create_window(
            winit::window::Window::default_attributes()
                .with_visible(false)
                .with_active(false)
                .with_decorations(false)
                .with_inner_size(PhysicalSize::new(width, height)),
        )
        .unwrap(),
    );
    // Place the test on the 240 Hz output, even when rendering on the other GPU.
    if let Some(output) =
        window.available_monitors().find(|m| m.refresh_rate_millihertz().is_some_and(|f| f.abs_diff(240_000) < 1000))
    {
        window.set_outer_position(output.position());
    }
    if let Some(monitor) = window.current_monitor() {
        use windows_sys::Win32::Graphics::Gdi::*;
        let mut info: DISPLAY_DEVICEW = unsafe { std::mem::zeroed() };
        info.cb = std::mem::size_of_val(&info) as u32;
        let string = |a: &[u16]| String::from_utf16_lossy(&a[..a.iter().position(|&n| n == 0).unwrap_or(a.len())]);
        for i in 0.. {
            if unsafe { EnumDisplayDevicesW(std::ptr::null(), i, &mut info, 0) } == 0 {
                break;
            }
            if Some(string(&info.DeviceName)) == monitor.name() {
                println!(
                    "OUTPUT {} {:?} {} mHz",
                    string(&info.DeviceString),
                    monitor.size(),
                    monitor.refresh_rate_millihertz().unwrap_or(0)
                );
                break;
            }
        }
    }
    sample("window", None);
    let (gpu, screen) = Gpu::open(Some(&window), false, false).unwrap();
    let mut screen = screen.unwrap();
    let selected = gpu.describe();
    println!("DEVICE {selected}");
    sample("device", drained(&gpu));
    screen.set_vsync(true);
    let swap = Instant::now();
    screen.resize(&gpu, width, height);
    crate::gpu::profile("swap", swap);
    sample("surface", drained(&gpu));
    let mut renderer = Renderer::new(&gpu, screen.format(), false).unwrap();
    sample("renderer", drained(&gpu));
    let mut timings = Vec::new();
    let mut wall = Vec::new();
    let mut gpu_times = Vec::new();
    let mut covers = Vec::new();
    let mut draw = |i: usize, ctx: &mut Context, renderer: &mut Renderer, gpu: &Gpu, screen: &mut Screen| {
        if large && i == 2 {
            for key in 0..64u8 {
                covers.push(ctx.add_image(40, 40, [key * 3, 120, 190, 255].repeat(40 * 40)));
            }
        }
        let start = Instant::now();
        renderer.poll_stats();
        let gpu_ms = renderer.stats().gpu_ms_last.take();
        ctx.begin_frame(vec2(width as f32, height as f32), 1., i as f64 / 240., &[]);
        if i > 0 {
            region(ctx, "tiny", rect(20., 20., width as f32 - 96., height as f32 - 59.), |ui| {
                ui.label("Sign in");
                ui.label("Continue in your browser");
                ui.button("Continue");
                if i > 1 {
                    ui.spacing = 0.;
                    crate::widgets::scroll::restore_scroll_offset(ui, "scroll", vec2(0., (i * 7) as f32));
                    ScrollArea::new().show_rows(ui, 52., 5000, |ui, range| {
                        for row in range {
                            let area = ui.allocate(vec2(width as f32 - 116., 52.));
                            let mut pos = area.min;
                            if large {
                                ui.painter().image(
                                    rect(pos.x, pos.y, 40., 40.),
                                    4.,
                                    covers[row % covers.len()],
                                    rect(0., 0., 1., 1.),
                                    Color::WHITE,
                                );
                                pos.x += 52.;
                            }
                            let l = ui.layout_text(&format!("Track {row}"), &TextStyle::new(16.));
                            ui.painter().text(pos, &l, Color::WHITE);
                            let l = ui.layout_text("Artist", &TextStyle::new(14.));
                            ui.painter().text(pos + vec2(0., 22.), &l, Color::WHITE);
                        }
                    });
                }
            });
        }
        ctx.end_frame();
        send_images(renderer, ctx);
        let ui = start.elapsed();
        let Acquired::Frame(frame) = screen.acquire(gpu) else { panic!("no picture to draw on") };
        let t = Instant::now();
        renderer.render(&ctx.paint.data, frame.target(), width, height);
        let cpu = ui + t.elapsed();
        screen.present(gpu, frame);
        if (62..362).contains(&i) {
            wall.push(start.elapsed().as_secs_f64() * 1000.);
            if let Some(ms) = gpu_ms {
                gpu_times.push(ms);
            }
            timings.push(cpu.as_secs_f64() * 1000.);
        }
    };
    let frame_start = Instant::now();
    draw(usize::from(profile), &mut ctx, &mut renderer, &gpu, &mut screen);
    if profile {
        assert!(gpu.wait());
    }
    crate::window_frame::native::show_no_activate(&window);
    crate::gpu::profile("frame", frame_start);
    crate::gpu::profile("start", start_first);
    sample("empty", drained(&gpu));
    draw(1, &mut ctx, &mut renderer, &gpu, &mut screen);
    sample("tiny", drained(&gpu));
    for i in 2..if profile { 2 } else { 362 } {
        draw(i, &mut ctx, &mut renderer, &gpu, &mut screen);
    }

    sample("scroll", drained(&gpu));
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let RawWindowHandle::Win32(handle) = window.window_handle().unwrap().as_raw() else { unreachable!() };
    unsafe {
        ShowWindow(handle.hwnd.get(), SW_SHOWMINNOACTIVE);
    }
    renderer.rest();
    sample("rest", drained(&gpu));
    unsafe {
        ShowWindow(handle.hwnd.get(), SW_HIDE);
    }
    drop(renderer);
    let resume = std::env::var_os("GLASS_RESUME").is_some();
    if !resume {
        screen.resize(&gpu, 1, 1);
        sample("sleep", drained(&gpu));
    }
    ctx.forget_drawing();
    drop(screen);
    drop(gpu);
    sample("released", None);
    if std::env::var_os("GLASS_HEAPS").is_some() {
        std::thread::sleep(Duration::from_millis(250));
        sample("before_compact", None);
        let started = Instant::now();
        let ok = super::tray::compact();
        println!("COMPACT {ok} {:?}", started.elapsed());
        sample("compact", None);
    }
    let cycles = std::env::var("GLASS_CYCLES").ok().and_then(|s| s.parse::<usize>().ok()).unwrap_or(1);
    for cycle in 1..=if resume { cycles } else { 0 } {
        let suffix = if cycle == 1 { String::new() } else { cycle.to_string() };
        std::thread::sleep(Duration::from_millis(250));
        sample(&format!("settled{suffix}"), None);
        RESTORING.set(true);
        let start = Instant::now();
        let (gpu, screen) = Gpu::open(Some(&window), false, false).unwrap();
        let mut screen = screen.unwrap();
        screen.set_vsync(true);
        let device_ms = start.elapsed().as_secs_f64() * 1000.;
        let swap = Instant::now();
        screen.resize(&gpu, width, height);
        crate::gpu::profile("swap", swap);
        let mut renderer = Renderer::new(&gpu, screen.format(), false).unwrap();
        let frame_start = Instant::now();
        let ready_ms = start.elapsed().as_secs_f64() * 1000.;
        draw(1, &mut ctx, &mut renderer, &gpu, &mut screen);
        assert!(gpu.wait());
        assert_eq!(unsafe { IsWindowVisible(handle.hwnd.get()) }, 0);
        crate::window_frame::native::show_no_activate(&window);
        crate::gpu::profile("frame", frame_start);
        let show_ms = start.elapsed().as_secs_f64() * 1000.;
        assert_eq!(gpu.describe(), selected, "adapter changed on restore");
        println!("RESUME{suffix} {device_ms:.3} {ready_ms:.3} {show_ms:.3}");
        RESTORING.set(profile);
        sample(&format!("shown{suffix}"), drained(&gpu));
        unsafe {
            ShowWindow(handle.hwnd.get(), SW_HIDE);
        }
        drop(renderer);
        ctx.forget_drawing();
        drop(screen);
        drop(gpu);
    }
    if profile {
        return;
    }
    if std::env::var_os("GLASS_HEAPS").is_some() {
        drop(ctx);
        sample("without_context", None);
        super::tray::compact();
        sample("final_compact", None);
    }
    timings.sort_by(f64::total_cmp);
    wall.sort_by(f64::total_cmp);
    gpu_times.sort_by(f32::total_cmp);
    println!("TIMING {:.4} {:.4} {:.4}", timings[149], timings[284], timings[296]);
    println!("WALL {:.4} {:.4} {:.4}", wall[149], wall[284], wall[296]);
    let n = gpu_times.len();
    if n > 0 {
        println!("GPU_TIME {:.4} {:.4} {n}", gpu_times[(n - 1) / 2], gpu_times[(n * 99).div_ceil(100) - 1]);
    }
}

fn heap_sample(name: &str) {
    use windows_sys::Win32::System::Memory::*;
    let mut busy = 0u64;
    let mut committed = 0u64;
    let mut private = 0usize;
    // Only walk the default heap, whose lifetime is the process. No
    // allocations, logs or other locks while holding its serialization lock.
    unsafe {
        let heap = GetProcessHeap();
        let mut e: PROCESS_HEAP_ENTRY = std::mem::zeroed();
        if HeapLock(heap) != 0 {
            while HeapWalk(heap, &mut e) != 0 {
                if e.wFlags & 4 != 0 {
                    busy += e.cbData as u64;
                }
                if e.wFlags & 1 != 0 {
                    committed += e.Anonymous.Region.dwCommittedSize as u64;
                }
            }
            HeapUnlock(heap);
        }
        let mut m: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
        let mut cursor = 0usize;
        while VirtualQuery(cursor as _, &mut m, std::mem::size_of_val(&m)) != 0 {
            if m.State == MEM_COMMIT && m.Type == MEM_PRIVATE {
                private += m.RegionSize;
            }
            cursor = m.BaseAddress as usize + m.RegionSize;
        }
    }
    println!("HEAP {name} {busy} {committed} {private}");
}

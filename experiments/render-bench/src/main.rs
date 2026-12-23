#![windows_subsystem = "windows"]
// Throwaway comparison of ways to put the widget on screen. Mode is argv[1]: a b c d e.
use windows::{core::*, Foundation::Numerics::*, Graphics::DirectX::*, Graphics::SizeInt32, UI::Composition::*, UI::Color,
 Win32::{Foundation::*, Graphics::{Direct2D::{*, Common::*}, Direct3D::*, Direct3D11::*, DirectWrite::*, Dxgi::{*, Common::*}, Dwm::*, Gdi::*},
 System::{Com::*, WinRT::{*, Composition::*}, LibraryLoader::*}, UI::{WindowsAndMessaging::*, HiDpi::*}}};
unsafe extern "system" fn wp(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT { unsafe { if m == WM_DESTROY { PostQuitMessage(0) } DefWindowProcW(h, m, w, l) } }
fn draw(rt: &ID2D1RenderTarget, bg: bool, s: f32) { unsafe {
  let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap();
  let f = dw.CreateTextFormat(w!("Segoe UI Variable"), None, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, 12.0*s, w!("en-us")).unwrap();
  let c = |r,g,b,a| D2D1_COLOR_F { r, g, b, a };
  rt.Clear(Some(&c(0.,0.,0.,0.)));
  let br = |x: D2D1_COLOR_F| rt.CreateSolidColorBrush(&x, None).unwrap();
  if bg { rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: D2D_RECT_F{left:0.,top:0.,right:380.*s,bottom:180.*s}, radiusX: 24.*s, radiusY: 24.*s }, &br(c(0.15,0.15,0.17,1.0))); }
  let t = br(c(1.,1.,1.,0.95));
  for i in 0..20 { let (x,y)=(20.+(i%4) as f32*88., 12.+(i/4) as f32*22.); let s16: Vec<u16> = format!("Text {i}").encode_utf16().collect();
    rt.DrawText(&s16, &f, &D2D_RECT_F{left:x*s,top:y*s,right:(x+80.)*s,bottom:(y+20.)*s}, &t, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL); }
  for i in 0..4 { rt.DrawEllipse(&D2D1_ELLIPSE{point: Vector2{x:(50.+i as f32*88.)*s,y:148.*s}, radiusX:16.*s, radiusY:16.*s}, &t, 5.*s, None); }
}}
fn layered(h: HWND, w: i32, ht: i32, s: f32, bg: bool, at: POINT) { unsafe {
  let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: -ht, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
  let dc = CreateCompatibleDC(None); let mut bits = std::ptr::null_mut();
  let bmp = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap(); let old = SelectObject(dc, bmp.into());
  let fac: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).unwrap();
  let rt = fac.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES { r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE, pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96., dpiY: 96., ..Default::default() }).unwrap();
  rt.BindDC(dc, &RECT{left:0,top:0,right:w,bottom:ht}).unwrap(); rt.BeginDraw(); draw(&rt, bg, s); rt.EndDraw(None, None).unwrap();
  UpdateLayeredWindow(h, None, Some(&at), Some(&SIZE{cx:w,cy:ht}), Some(dc), Some(&POINT::default()), COLORREF(0), Some(&BLENDFUNCTION{BlendOp:0,BlendFlags:0,SourceConstantAlpha:255,AlphaFormat:1}), ULW_ALPHA).unwrap();
  SelectObject(dc, old); let _ = DeleteObject(bmp.into()); let _ = DeleteDC(dc);
}}

// Backdrop experiment: argv[1]=v, argv[2]=variant 0..5. See RESULTS.md.
#[repr(C)] struct Accent { state: u32, flags: u32, color: u32, anim: u32 }
#[repr(C)] struct Wca { attr: u32, data: *mut core::ffi::c_void, size: usize }
unsafe extern "system" fn wp2(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT { unsafe {
  if m == WM_NCCALCSIZE { return LRESULT(0) }
  if m == WM_NCACTIVATE { return DefWindowProcW(h, m, w, LPARAM(0)) }
  DefWindowProcW(h, m, w, l) } }
fn variant(v: i32) { unsafe {
  let hi = GetModuleHandleW(None).unwrap();
  RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(wp2), hInstance: hi.into(), lpszClassName: w!("rv"), ..Default::default() });
  let style = if v == 1 || v == 3 { WS_POPUP | WS_CAPTION | WS_THICKFRAME | WS_SYSMENU } else { WS_POPUP };
  let hw = CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST, w!("rv"), w!("rv"), style, 40 + (v % 3) * 190, 40 + (v / 3) * 150, 170, 130, None, None, Some(hi.into()), None).unwrap();
  let q = CreateDispatcherQueueController(DispatcherQueueOptions{dwSize:12,threadType:DQTYPE_THREAD_CURRENT,apartmentType:DQTAT_COM_NONE}).unwrap();
  let on = BOOL(1);
  if v != 4 { let r = DwmSetWindowAttribute(hw, DWMWA_USE_HOSTBACKDROPBRUSH, &on as *const _ as _, 4); eprintln!("{v} attr {r:?}"); }
  if v == 2 || v == 3 { let t = 3u32; let r = DwmSetWindowAttribute(hw, DWMWA_SYSTEMBACKDROP_TYPE, &t as *const _ as _, 4); eprintln!("{v} sbt {r:?}");
    let _ = DwmExtendFrameIntoClientArea(hw, &windows::Win32::UI::Controls::MARGINS{cxLeftWidth:-1,cxRightWidth:-1,cyTopHeight:-1,cyBottomHeight:-1}); let _ = SendMessageW(hw, WM_NCACTIVATE, Some(WPARAM(1)), Some(LPARAM(-1))); }
  if v == 4 { let mut a = Accent{state:5,flags:0,color:0,anim:0}; let mut d = Wca{attr:19,data:&mut a as *mut _ as _,size:16};
    let f: unsafe extern "system" fn(HWND,*mut Wca)->BOOL = std::mem::transmute(GetProcAddress(GetModuleHandleW(w!("user32.dll")).unwrap(), s!("SetWindowCompositionAttribute")).unwrap()); eprintln!("4 accent {:?}", f(hw,&mut d)); }
  let c = Compositor::new().unwrap(); let t = c.cast::<ICompositorDesktopInterop>().unwrap().CreateDesktopWindowTarget(hw, false).unwrap();
  let root = c.CreateContainerVisual().unwrap(); let sz = Vector2{x:170.,y:130.}; root.SetSize(sz).unwrap();
  if v != 2 && v != 3 { let g = c.CreateRoundedRectangleGeometry().unwrap(); g.SetSize(sz).unwrap(); g.SetCornerRadius(Vector2{x:24.,y:24.}).unwrap();
    root.SetClip(&c.CreateGeometricClipWithGeometry(&g).unwrap()).unwrap();
    let s = c.CreateSpriteVisual().unwrap(); s.SetSize(sz).unwrap(); s.SetBrush(&c.CreateHostBackdropBrush().unwrap()).unwrap(); root.Children().unwrap().InsertAtTop(&s).unwrap(); }
  t.SetRoot(&root).unwrap(); let _ = ShowWindow(hw, SW_SHOWNOACTIVATE);
  if v == 2 || v == 3 { SendMessageW(hw, WM_NCACTIVATE, Some(WPARAM(0)), Some(LPARAM(0))); SendMessageW(hw, WM_NCACTIVATE, Some(WPARAM(1)), Some(LPARAM(0))); }
  if v == 5 { let _ = SetWindowLongPtrW(hw, GWL_EXSTYLE, (WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST).0 as isize); let ok = SetForegroundWindow(hw); std::thread::sleep(std::time::Duration::from_millis(300)); eprintln!("5 foreground {ok:?} {}", GetForegroundWindow() == hw); }
  let _k = (q, c, t); let mut msg = MSG::default(); while GetMessageW(&mut msg, None, 0, 0).into() { DispatchMessageW(&msg); }
}}
fn main() { unsafe {
  let mode = std::env::args().nth(1).unwrap_or("a".into()); let m = mode.as_str(); if m == "v" { return variant(std::env::args().nth(2).unwrap().parse().unwrap()) }
  let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
  let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
  let hi = GetModuleHandleW(None).unwrap();
  RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(wp), hInstance: hi.into(), lpszClassName: w!("rb"), ..Default::default() });
  let s = GetDpiForSystem() as f32 / 96.; let (w, h) = ((380.*s) as i32, (180.*s) as i32); let at = POINT{x:60,y:60};
  let mk = |ex, owner| CreateWindowExW(ex | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("rb"), w!("rb"), WS_POPUP, at.x, at.y, w, h, owner, None, Some(hi.into()), None).unwrap();
  let mut keep: Vec<IUnknown> = vec![]; let mut hold = None;
  if m == "a" { let hw = mk(WS_EX_LAYERED, None); layered(hw, w, h, s, true, at); let _ = ShowWindow(hw, SW_SHOWNOACTIVATE); let _ = SetWindowPos(hw, Some(HWND_BOTTOM), 0,0,0,0, SWP_NOMOVE|SWP_NOSIZE|SWP_NOACTIVATE); }
  else {
    let hw = mk(WS_EX_NOREDIRECTIONBITMAP, None);
    let q = CreateDispatcherQueueController(DispatcherQueueOptions{dwSize:12,threadType:DQTYPE_THREAD_CURRENT,apartmentType:DQTAT_COM_NONE}).unwrap();
    let on = BOOL(1); let _ = DwmSetWindowAttribute(hw, DWMWA_USE_HOSTBACKDROPBRUSH, &on as *const _ as _, 4);
    let c = Compositor::new().unwrap(); let t = c.cast::<ICompositorDesktopInterop>().unwrap().CreateDesktopWindowTarget(hw, false).unwrap();
    let root = c.CreateContainerVisual().unwrap(); let sz = Vector2{x:w as f32,y:h as f32}; root.SetSize(sz).unwrap();
    let g = c.CreateRoundedRectangleGeometry().unwrap(); g.SetSize(sz).unwrap(); g.SetCornerRadius(Vector2{x:24.*s,y:24.*s}).unwrap();
    root.SetClip(&c.CreateGeometricClipWithGeometry(&g).unwrap()).unwrap();
    let add = |b: &CompositionBrush| { let v = c.CreateSpriteVisual().unwrap(); v.SetSize(sz).unwrap(); v.SetBrush(b).unwrap(); root.Children().unwrap().InsertAtTop(&v).unwrap(); };
    add(&c.CreateHostBackdropBrush().unwrap().cast().unwrap());
    add(&c.CreateColorBrushWithColor(Color{A:90,R:30,G:30,B:34}).unwrap().cast().unwrap());
    if m != "e" {
      let mut dev = None; D3D11CreateDevice(None, if m=="c" {D3D_DRIVER_TYPE_HARDWARE} else {D3D_DRIVER_TYPE_WARP}, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, None).unwrap();
      let dx: IDXGIDevice = dev.unwrap().cast().unwrap(); let d2f: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).unwrap(); let d2 = d2f.CreateDevice(&dx).unwrap();
      let gd = c.cast::<ICompositorInterop>().unwrap().CreateGraphicsDevice(&d2).unwrap();
      let sf = gd.CreateDrawingSurface2(SizeInt32{Width:w,Height:h}, DirectXPixelFormat::B8G8R8A8UIntNormalized, DirectXAlphaMode::Premultiplied).unwrap();
      let si: ICompositionDrawingSurfaceInterop = sf.cast().unwrap(); let mut off = POINT::default(); let dc: ID2D1DeviceContext = si.BeginDraw(None, &mut off).unwrap();
      dc.SetTransform(&Matrix3x2::translation(off.x as f32, off.y as f32)); draw(&dc.cast().unwrap(), false, s); si.EndDraw().unwrap();
      add(&c.CreateSurfaceBrushWithSurface(&sf).unwrap().cast().unwrap());
      if m != "d" { keep.extend([dx.cast().unwrap(), d2.cast().unwrap(), gd.cast().unwrap()]); }
    }
    t.SetRoot(&root).unwrap();
    let _ = ShowWindow(hw, SW_SHOWNOACTIVATE); let _ = SetWindowPos(hw, Some(HWND_BOTTOM), 0,0,0,0, SWP_NOMOVE|SWP_NOSIZE|SWP_NOACTIVATE);
    if m == "e" { let c2 = mk(WS_EX_LAYERED | WS_EX_TRANSPARENT, Some(hw)); layered(c2, w, h, s, false, at); let _ = ShowWindow(c2, SW_SHOWNOACTIVATE); }
    hold = Some((q, c, t));
  }
  let _ = (&keep, &hold);
  let mut msg = MSG::default(); while GetMessageW(&mut msg, None, 0, 0).into() { DispatchMessageW(&msg); }
}}

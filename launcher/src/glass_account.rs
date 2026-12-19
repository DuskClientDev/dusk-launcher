//! Settings' Account card in the glass look, as the mockup's: who plays now (a big head, the
//! name, how), and the Microsoft card beside it with its white Sign in with Microsoft button.
//!
//! Not in the mockup, kept in its patterns: the Microsoft accounts already signed in (in the
//! Microsoft card, with Play as, Refresh and Sign out), the sign-in's code, progress and problems.

use super::*;
use std::path::PathBuf;
use std::sync::Arc;
use crate::glass_ui::{self as ui, white, Tone};
use dusk_theme::glass::{ink, radius};

impl Launcher {
    pub(super) fn glass_account(&mut self, cx: &mut Context<Self>) -> Div {
        let wide = self.window_width >= crate::glass_home::WIDE;
        // Signed out, "who plays" would only repeat the Microsoft card's call to sign in.
        if self.accounts.selected().is_none() {
            return div().child(self.glass_microsoft_card(cx).w_full());
        }
        let left = self.glass_who_plays();
        let right = self.glass_microsoft_card(cx);
        if wide {
            div()
                .flex()
                .flex_row()
                .gap(px(8.))
                .child(left.flex_1().min_w(px(280.)).p(px(20.)))
                .child(right.flex_none().w(px(360.)))
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(left.w_full().min_w_0().p(px(20.)))
                .child(right.w_full())
        }
    }

    /// The player now.
    fn glass_who_plays(&self) -> Div {
        let t = self.theme;
        let (uuid, name, status) = match self.accounts.selected() {
            Some(a) => (
                Some(a.uuid.clone()),
                a.name.clone(),
                (Tone::Live, tr("Microsoft account · online servers too")),
            ),
            None => (
                None,
                tr("Sign in with Microsoft").to_string(),
                (Tone::Off, tr(account::NEEDS_OWNER)),
            ),
        };
        let head = div()
            .flex_none()
            .size(px(56.))
            .rounded(px(14.))
            .overflow_hidden()
            .child(
                self.profile_heads
                    .draw(uuid.as_deref(), 56., self.scale, &t),
            );
        let header = div().flex().items_center().gap(px(16.)).child(head).child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .gap(px(10.))
                .child(
                    div()
                        .font_family(dusk_theme::glass::DISPLAY_FONT)
                        .font_weight(FontWeight::SEMIBOLD)
                        // A compact summary: the top bar and the account rows name the
                        // player too, so this is no page headline.
                        .text_size(px(22.))
                        .line_height(px(28.))
                        .text_color(white(ink::FULL))
                        .truncate()
                        .child(name),
                )
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(8.))
                        .child(ui::dot(status.0).mt(px(7.)))
                        .child(
                            ui::text(14., FontWeight::NORMAL, 0.65)
                                .flex_1()
                                .min_w_0()
                                .line_height(px(21.))
                                .child(status.1),
                        ),
                ),
        );

        div().flex().flex_col().child(header)
    }

    /// The Microsoft card: the accounts signed in here, then adding one (the mockup's card).
    fn glass_microsoft_card(&mut self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let has_accounts = !self.accounts.accounts.is_empty();
        let (rows, _) = if has_accounts {
            ui::flat_rows(|| self.microsoft_rows(cx))
        } else {
            (div(), 0)
        };
        let (title, detail, action) = self.sign_in_parts(cx);
        let configured = account::client_id().is_some();
        let idle = self.sign_in_state.is_none()
            || matches!(self.sign_in_state, Some(SignInState::Done(_)));
        let first = !has_accounts && self.sign_in_target.is_none();
        let heading = if first {
            tr("Play online with your Microsoft account").to_string()
        } else {
            title
        };
        let note: AnyElement = if first && configured && self.sign_in_state.is_none() {
            div()
                .child(tr(
                    "Sign in with the account that owns Minecraft: Java Edition. Your name and \
                     skin come along to online servers, like in other launchers.",
                ))
                .into_any_element()
        } else {
            detail.into_any_element()
        };
        // Adding an account is the mockup's white button; signing one in again, the code and
        // the waiting keep their own buttons.
        let button: Option<AnyElement> = if idle && self.sign_in_target.is_none() {
            Some(
                keyboard(
                    div()
                        .id("glass-sign-in")
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(10.))
                        .h(px(48.))
                        .w_full()
                        .mt(px(24.))
                        .rounded(px(radius::ROW))
                        .bg(gpui::white())
                        // On a light plate, Microsoft's white button keeps an edge.
                        .when(ui::light(), |d| d.border_1().border_color(ui::white(0.15)))
                        .cursor_pointer()
                        .hover(|s| s.opacity(0.9))
                        .active(|s| s.opacity(0.8))
                        .font_family(dusk_theme::glass::FONT)
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(gpui::rgb(0x100a1f))
                        .child(microsoft::logo(18.))
                        .child(tr("Sign in with Microsoft")),
                    &t,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.start_sign_in();
                    cx.notify();
                }))
                .into_any_element(),
            )
        } else {
            action.map(|a| div().mt(px(20.)).child(a).into_any_element())
        };
        div()
            .flex()
            .flex_col()
            .rounded(px(16.))
            .bg(white(0.045))
            .border_1()
            .border_color(white(ui::edge::REST))
            .p(px(24.))
            .when(has_accounts, |d| {
                d.child(rows.mx(px(-16.)).mt(px(-16.)).mb(px(16.)))
            })
            .child(microsoft::logo(36.))
            .child(
                div()
                    .mt(px(20.))
                    .font_family(dusk_theme::glass::DISPLAY_FONT)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(22.))
                    .line_height(px(27.5))
                    .text_color(white(ink::FULL))
                    .child(heading),
            )
            .child(
                ui::text(14., FontWeight::NORMAL, 0.65)
                    .mt(px(8.))
                    .line_height(px(21.7))
                    .child(note),
            )
            .children(button)
            .when(configured, |d| {
                d.child(
                    ui::text(12., FontWeight::NORMAL, 0.45)
                        .mt(px(12.))
                        .line_height(px(18.))
                        .child(tr(
                            "Microsoft's own page opens in your browser. Dusk never sees your \
                             password.",
                        )),
                )
            })
    }

    fn skin_library_dir() -> PathBuf {
        crate::backend::data_dir().join("skins").join("library")
    }

    fn skin_selected_path() -> PathBuf {
        crate::backend::data_dir().join("skins").join("selected.txt")
    }

    fn skin_selected_name() -> String {
        std::fs::read_to_string(Self::skin_selected_path()).ok().unwrap_or_default().trim().to_string()
    }

    fn skin_preview_path(name: &str) -> PathBuf {
        crate::backend::data_dir().join("skins").join("previews").join(format!("{name}.png"))
    }

    fn ensure_skin_preview(name: &str) {
        let src = Self::skin_library_dir().join(format!("{name}.png"));
        let dst = Self::skin_preview_path(name);
        if dst.exists() {
            // regenerate if source is newer
            let sm = std::fs::metadata(&src).and_then(|m| m.modified()).ok();
            let dm = std::fs::metadata(&dst).and_then(|m| m.modified()).ok();
            if let (Some(sm), Some(dm)) = (sm, dm) { if dm >= sm { return; } } else { return; }
        }
        let Ok(bytes) = std::fs::read(&src) else { return; };
        let Some((rgba, w, h)) = render_skin_preview(&bytes) else { return; };
        if let Some(parent) = dst.parent() { let _ = std::fs::create_dir_all(parent); }
        let Some(img) = image::RgbaImage::from_raw(w as u32, h as u32, rgba) else { return; };
        let _ = img.save(&dst);
    }

    fn skin_preview_image(&self, name: &str) -> Option<Arc<gpui::RenderImage>> {
        let path = Self::skin_preview_path(name);
        if !path.exists() { Self::ensure_skin_preview(name); }
        let bytes = std::fs::read(path).ok()?;
        let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
        let (w, h) = (img.width() as usize, img.height() as usize);
        let texels: Vec<[u8; 4]> = img.into_raw().chunks_exact(4).map(|p| [p[0],p[1],p[2],p[3]]).collect();
        // bake at 1x logical, crisp pixels
        Some(art::bake(&texels, w, h, 1.0, 1.0))
    }

    pub(super) fn skins_page(&mut self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let mut body = div().flex().flex_col().gap(px(14.)).w_full().min_w_0();
        body = body.child(
            div().flex().flex_col().gap(px(4.))
                .child(
                    div().font_family(dusk_theme::glass::DISPLAY_FONT).font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(28.)).text_color(white(ink::FULL)).child(tr("Skins").to_string())
                )
                .child(ui::text(13., FontWeight::NORMAL, ink::QUIET).child(tr("Manage your local skin library. Import PNGs, keep favorites, and select the one you want to use.")))
        );
        body = body.child(self.skin_library_card(cx));
        body
    }

    pub(super) fn skin_library_card(&mut self, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let dir = crate::backend::data_dir().join("skins").join("library");
        let _ = std::fs::create_dir_all(&dir);
        let mut skins: Vec<String> = std::fs::read_dir(&dir)
            .ok()
            .into_iter()
            .flat_map(|r| r.flatten())
            .filter_map(|e| {
                let p = e.path();
                let ext = p.extension()?.to_str()?.to_lowercase();
                if ext != "png" { return None; }
                Some(p.file_stem()?.to_str()?.to_string())
            })
            .collect();
        skins.sort();
        let selected = Self::skin_selected_name();
        let mut card = div()
            .flex().flex_col().gap(px(10.))
            .rounded(px(16.)).bg(white(0.045)).border_1().border_color(white(ui::edge::REST)).p(px(24.));
        card = card.child(
            div().font_family(dusk_theme::glass::DISPLAY_FONT).font_weight(FontWeight::SEMIBOLD)
                .text_size(px(20.)).text_color(white(ink::FULL)).child(tr("Skins").to_string()),
        );
        card = card.child(ui::text(13., FontWeight::NORMAL, 0.65).line_height(px(20.)).child(tr(
            "Save skin PNGs to your local library. Select one to preview it in 3D here."
        )));

        // 3D preview of selected skin
        let preview = if !selected.is_empty() {
            self.skin_preview_image(&selected)
        } else {
            skins.first().and_then(|n| self.skin_preview_image(n))
        };
        let preview_name = if !selected.is_empty() { selected.clone() } else { skins.first().cloned().unwrap_or_default() };
        let mut preview_row = div().flex().items_start().gap(px(16.)).w_full();
        let preview_box = div()
            .flex().items_center().justify_center()
            .w(px(170.)).h(px(240.)).flex_none()
            .rounded(px(12.)).bg(white(0.03)).border_1().border_color(white(ui::edge::REST))
            .overflow_hidden();
        let preview_box = if let Some(preview_img) = preview {
            preview_box.child(gpui::img(preview_img).max_w(px(150.)).max_h(px(220.)).object_fit(gpui::ObjectFit::Contain))
        } else {
            preview_box.child(ui::text(12., FontWeight::NORMAL, ink::QUIET).child(tr("No preview")))
        };
        preview_row = preview_row.child(preview_box);
        preview_row = preview_row.child(
            div().flex().flex_col().gap(px(6.)).min_w_0()
                .child(ui::text(12., FontWeight::NORMAL, ink::QUIET).child(tr("Selected skin")))
                .child(ui::text(16., FontWeight::MEDIUM, ink::FULL).child(if preview_name.is_empty() { tr("None").to_string() } else { preview_name.clone() }))
                .child(ui::text(12., FontWeight::NORMAL, 0.55).line_height(px(18.)).child(tr("Import a PNG skin, then click Use. The preview is a local 3D-style render.")))
        );
        card = card.child(preview_row);
        let mut actions = div().flex().flex_wrap().gap(px(8.));
        actions = actions.child(
            button("skin-import", "Import skin PNG", Kind::Secondary, &t)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    let paths = cx.prompt_for_paths(PathPromptOptions {
                        files: true,
                        directories: false,
                        multiple: false,
                        prompt: Some("Choose a skin PNG".into()),
                    });
                    let entity = cx.entity().downgrade();
                    cx.spawn(async move |_, cx| {
                        let Ok(Ok(Some(paths))) = paths.await else { return; };
                        let Some(path) = paths.into_iter().next() else { return; };
                        let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("skin").to_string();
                        let dir = crate::backend::data_dir().join("skins").join("library");
                        let _ = std::fs::create_dir_all(&dir);
                        let dest = dir.join(format!("{name}.png"));
                        let _ = std::fs::copy(&path, &dest);
                        Self::ensure_skin_preview(&name);
                        let _ = entity.update(cx, |_, cx| cx.notify());
                    }).detach();
                }))
        );
        actions = actions.child(
            button("skin-open-folder", "Open skins folder", Kind::Ghost, &t)
                .on_click(|_, _, cx| {
                    let dir = crate::backend::data_dir().join("skins").join("library");
                    let _ = std::fs::create_dir_all(&dir);
                    crate::glass_toast::open(cx, &dir);
                })
        );
        card = card.child(actions);
        if skins.is_empty() {
            card = card.child(ui::text(13., FontWeight::NORMAL, ink::QUIET).child(tr("No saved skins yet.")));
        } else {
            for name in skins {
                let is_sel = name == selected;
                let n = name.clone();
                let row = div().flex().items_center().justify_between().gap(px(8.)).w_full()
                    .px(px(10.)).py(px(8.)).rounded(px(8.))
                    .bg(if is_sel { ui::color(ui::look().accent).opacity(0.10) } else { white(0.03) })
                    .border_1().border_color(if is_sel { ui::color(ui::look().accent_soft).opacity(0.4) } else { white(ui::edge::REST) })
                    .child(div().flex().items_center().gap(px(8.))
                        .child(ui::icon("user", 16., if is_sel { ui::color(ui::look().accent_soft) } else { white(0.6) }))
                        .child(ui::text(14., if is_sel { FontWeight::MEDIUM } else { FontWeight::NORMAL }, ink::FULL).child(name.clone()))
                        .children(is_sel.then(|| ui::text(12., FontWeight::NORMAL, ink::QUIET).child(tr("Selected")))))
                    .child(
                        button(SharedString::from(format!("skin-use-{n}")), "Use", Kind::Ghost, &t)
                            .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                                let dir = crate::backend::data_dir().join("skins");
                                let _ = std::fs::create_dir_all(&dir);
                                let _ = std::fs::write(dir.join("selected.txt"), &n);
                                // also copy to selected.png for easy use
                                let src = dir.join("library").join(format!("{n}.png"));
                                let dst = dir.join("selected.png");
                                let _ = std::fs::copy(&src, &dst);
                                Self::ensure_skin_preview(&n);
                                cx.notify();
                            }))
                    );
                card = card.child(row);
            }
        }
        card
    }
}

fn rgba_at(img: &image::RgbaImage, x: i32, y: i32) -> Option<[u8; 4]> {
    if x < 0 || y < 0 { return None; }
    let (w, h) = (img.width() as i32, img.height() as i32);
    if x >= w || y >= h { return None; }
    let p = img.get_pixel(x as u32, y as u32).0;
    Some(p)
}

fn skin_pixel(img: &image::RgbaImage, x: i32, y: i32) -> [u8; 4] {
    rgba_at(img, x, y).unwrap_or([0, 0, 0, 0])
}

fn blend(dst: &mut [u8; 4], src: [u8; 4]) {
    let sa = src[3] as f32 / 255.0;
    if sa <= 0.001 { return; }
    let da = dst[3] as f32 / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 0.001 { return; }
    for i in 0..3 {
        dst[i] = (((src[i] as f32 * sa) + (dst[i] as f32 * da * (1.0 - sa))) / out_a).clamp(0.0, 255.0) as u8;
    }
    dst[3] = (out_a * 255.0).clamp(0.0, 255.0) as u8;
}

fn shade(c: [u8; 4], f: f32) -> [u8; 4] {
    if c[3] == 0 { return c; }
    [((c[0] as f32) * f).clamp(0.0,255.0) as u8, ((c[1] as f32) * f).clamp(0.0,255.0) as u8, ((c[2] as f32) * f).clamp(0.0,255.0) as u8, c[3]]
}

fn put_pixel(buf: &mut [[u8;4]], w: usize, h: usize, x: i32, y: i32, c: [u8;4]) {
    if x < 0 || y < 0 { return; }
    let (x,y) = (x as usize, y as usize);
    if x >= w || y >= h { return; }
    blend(&mut buf[y*w + x], c);
}

#[derive(Clone, Copy)]
struct FaceUV { x:i32, y:i32, w:i32, h:i32 }

fn draw_face_iso(
    buf: &mut [[u8;4]], bw: usize, bh: usize,
    img: &image::RgbaImage, uv: FaceUV,
    ox: f32, oy: f32, sx: f32, sy: f32, // screen origin and axis steps
    ux: f32, uy: f32, vx: f32, vy: f32, // mapping from texture u,v to screen
    shade_f: f32, alpha_only: bool,
) {
    for v in 0..uv.h {
        for u in 0..uv.w {
            let mut p = skin_pixel(img, uv.x + u, uv.y + v);
            if alpha_only && p[3] == 0 { continue; }
            if p[3] == 0 && !alpha_only { continue; }
            if !alpha_only { p[3] = 255; }
            let p = shade(p, shade_f);
            let px = ox + (u as f32) * ux + (v as f32) * vx;
            let py = oy + (u as f32) * uy + (v as f32) * vy;
            // fill a small block (scale pixels)
            let ix = px.floor() as i32;
            let iy = py.floor() as i32;
            let sw = sx.abs().ceil().max(1.0) as i32;
            let sh = sy.abs().ceil().max(1.0) as i32;
            for dy in 0..sh { for dx in 0..sw { put_pixel(buf,bw,bh,ix+dx,iy+dy,p); } }
        }
    }
}

fn draw_cube_iso(buf: &mut [[u8;4]], bw: usize, bh: usize, img: &image::RgbaImage,
    x: f32, y: f32, z: f32, // model origin in pixels
    w: i32, h: i32, d: i32, // size in skin pixels
    top: FaceUV, front: FaceUV, right: FaceUV, left: Option<FaceUV>, back: Option<FaceUV>, bottom: Option<FaceUV>,
    scale: f32, alpha_only: bool,
) {
    // isometric projection
    let iso = |mx:f32,my:f32,mz:f32| -> (f32,f32) {
        let sx = (mx - mz) * scale;
        let sy = (mx + mz) * 0.5 * scale - my * scale;
        (x + sx, y + sy)
    };
    // top face (y = h, facing up): map u across width (x), v across depth (z)
    {
        let (ox,oy) = iso(0.0, h as f32, 0.0);
        draw_face_iso(buf,bw,bh,img,top, ox,oy, scale,scale, scale, scale*0.5, -scale, scale*0.5, 1.0, alpha_only);
    }
    // right side face (z = 0 side facing viewer-right in this projection)
    {
        let (ox,oy) = iso(w as f32, h as f32, 0.0);
        draw_face_iso(buf,bw,bh,img,right, ox,oy, scale,scale, -scale, scale*0.5, 0.0, -scale, 0.78, alpha_only);
    }
    // front face (x = 0? choose visible front)
    {
        let (ox,oy) = iso(0.0, h as f32, 0.0);
        draw_face_iso(buf,bw,bh,img,front, ox,oy, scale,scale, scale, scale*0.5, 0.0, -scale, 0.9, alpha_only);
    }
    // optional left/back/bottom not needed for this simple front-right view
    let _ = (left, back, bottom, z, d);
}

fn render_skin_preview(bytes: &[u8]) -> Option<(Vec<u8>, usize, usize)> {
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (sw, sh) = (img.width() as i32, img.height() as i32);
    if sw < 64 || (sh != 64 && sh != 32) { return None; }
    let legacy = sh == 32;

    // canvas
    let bw: usize = 220;
    let bh: usize = 300;
    let mut buf = vec![[0u8; 4]; bw*bh];

    let scale = 8.0f32;
    // base origin near top middle
    let base_x = (bw as f32) * 0.5;
    let base_y = 70.0f32;

    // helper UVs
    let uv = |x,y,w,h| FaceUV{x,y,w,h};
    // model Y: 0 at feet bottom. We'll place by part bottoms.
    // head (8x8x8) sits on top of body: body is 12, legs 12 => head bottom at 24
    let head_y = 24.0;
    // Body
    let body_y = 12.0;
    // legs/arms bottoms
    let leg_y = 0.0;
    let arm_y = 12.0;

    // Draw order back-to-front for this isometric: left leg/arm, body, right leg/arm, head
    // Left leg (viewer-left in model -> drawn behind)
    let l_leg_front = if legacy { uv(4,20,4,12) } else { uv(20,52,4,12) };
    let l_leg_top   = if legacy { uv(4,16,4,4) } else { uv(20,48,4,4) };
    let l_leg_right = if legacy { uv(0,20,4,12) } else { uv(16,52,4,12) };
    draw_cube_iso(&mut buf,bw,bh,&img, base_x-4.0*scale, base_y + (24.0-0.0)*scale*0.5, 0.0, 4,12,4, l_leg_top,l_leg_front,l_leg_right,None,None,None, scale,false);

    // Left arm
    let l_arm_front = if legacy { uv(44,20,4,12) } else { uv(36,52,4,12) };
    let l_arm_top   = if legacy { uv(44,16,4,4) } else { uv(36,48,4,4) };
    let l_arm_right = if legacy { uv(40,20,4,12) } else { uv(32,52,4,12) };
    draw_cube_iso(&mut buf,bw,bh,&img, base_x-8.0*scale, base_y + (24.0-12.0)*scale*0.5, 0.0, 4,12,4, l_arm_top,l_arm_front,l_arm_right,None,None,None, scale,false);

    // Body
    draw_cube_iso(&mut buf,bw,bh,&img, base_x-4.0*scale, base_y + (24.0-12.0)*scale*0.5, 0.0, 8,12,4,
        uv(20,16,8,4), uv(20,20,8,12), uv(16,20,4,12), None,None,None, scale,false);

    // Right leg (front)
    draw_cube_iso(&mut buf,bw,bh,&img, base_x, base_y + (24.0-0.0)*scale*0.5, 0.0, 4,12,4,
        uv(4,16,4,4), uv(4,20,4,12), uv(0,20,4,12), None,None,None, scale,false);

    // Right arm
    draw_cube_iso(&mut buf,bw,bh,&img, base_x+4.0*scale, base_y + (24.0-12.0)*scale*0.5, 0.0, 4,12,4,
        uv(44,16,4,4), uv(44,20,4,12), uv(40,20,4,12), None,None,None, scale,false);

    // Head
    draw_cube_iso(&mut buf,bw,bh,&img, base_x-4.0*scale, base_y + (24.0-24.0)*scale*0.5, 0.0, 8,8,8,
        uv(8,0,8,8), uv(8,8,8,8), uv(0,8,8,8), None,None,None, scale,false);

    // Overlay layers (hat, jacket, sleeves, pants) if 64x64
    if !legacy {
        // jacket
        draw_cube_iso(&mut buf,bw,bh,&img, base_x-4.0*scale, base_y + (24.0-12.0)*scale*0.5, 0.0, 8,12,4,
            uv(20,32,8,4), uv(20,36,8,12), uv(16,36,4,12), None,None,None, scale,true);
        // left leg pants
        draw_cube_iso(&mut buf,bw,bh,&img, base_x-4.0*scale, base_y + (24.0-0.0)*scale*0.5, 0.0, 4,12,4,
            uv(4,48,4,4), uv(4,52,4,12), uv(0,52,4,12), None,None,None, scale,true);
        // left sleeve
        draw_cube_iso(&mut buf,bw,bh,&img, base_x-8.0*scale, base_y + (24.0-12.0)*scale*0.5, 0.0, 4,12,4,
            uv(52,48,4,4), uv(52,52,4,12), uv(48,52,4,12), None,None,None, scale,true);
        // right leg pants
        draw_cube_iso(&mut buf,bw,bh,&img, base_x, base_y + (24.0-0.0)*scale*0.5, 0.0, 4,12,4,
            uv(4,32,4,4), uv(4,36,4,12), uv(0,36,4,12), None,None,None, scale,true);
        // right sleeve
        draw_cube_iso(&mut buf,bw,bh,&img, base_x+4.0*scale, base_y + (24.0-12.0)*scale*0.5, 0.0, 4,12,4,
            uv(44,32,4,4), uv(44,36,4,12), uv(40,36,4,12), None,None,None, scale,true);
        // hat
        draw_cube_iso(&mut buf,bw,bh,&img, base_x-4.0*scale, base_y + (24.0-24.0)*scale*0.5, 0.0, 8,8,8,
            uv(40,0,8,8), uv(40,8,8,8), uv(32,8,8,8), None,None,None, scale,true);
    }

    // trim transparent border
    let mut min_x=bw as i32; let mut min_y=bh as i32; let mut max_x=-1i32; let mut max_y=-1i32;
    for y in 0..bh { for x in 0..bw { if buf[y*bw+x][3] != 0 { min_x=min_x.min(x as i32); min_y=min_y.min(y as i32); max_x=max_x.max(x as i32); max_y=max_y.max(y as i32); } } }
    if max_x < min_x { return None; }
    let pad = 8i32;
    min_x=(min_x-pad).max(0); min_y=(min_y-pad).max(0); max_x=(max_x+pad).min(bw as i32-1); max_y=(max_y+pad).min(bh as i32-1);
    let ow=(max_x-min_x+1) as usize; let oh=(max_y-min_y+1) as usize;
    let mut out = Vec::with_capacity(ow*oh*4);
    for y in min_y..=max_y { for x in min_x..=max_x { out.extend_from_slice(&buf[(y as usize)*bw + (x as usize)]); } }
    Some((out, ow, oh))
}

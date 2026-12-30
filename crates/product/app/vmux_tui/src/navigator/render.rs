use crate::render::HitMap;
use crate::theme::Theme;
use crate::world::Rect;

use super::FileNavigator;
use super::browse::NavigatorListing;
use super::columns::NavigatorColumnCanvas;
use super::footer::NavigatorFooterCanvas;

pub struct NavigatorCanvas<'a> {
    pub out: &'a mut String,
    pub ws: Rect,
    pub theme: Theme,
    pub nav: &'a FileNavigator,
    pub hits: &'a mut HitMap,
}

impl From<NavigatorCanvas<'_>> for () {
    fn from(canvas: NavigatorCanvas<'_>) -> Self {
        let ws = canvas.ws;
        if ws.w < 30 || ws.h < 8 {
            return;
        }
        let nav = canvas.nav;
        let box_w = ws.w.saturating_sub(4).clamp(48, 110).min(ws.w);
        let box_h = ws.h.saturating_sub(2).clamp(12, 34).min(ws.h);
        let bx = ws.x + ws.w.saturating_sub(box_w) / 2;
        let by = ws.y + ws.h.saturating_sub(box_h) / 2;
        let rect = Rect {
            x: bx,
            y: by,
            w: box_w,
            h: box_h,
        };
        canvas.hits.nav_modal_rect = Some(rect);
        let inner_w = usize::from(box_w.saturating_sub(2));
        let (parent_w, center_w, preview_w) = if inner_w >= 72 {
            let parent_w = (inner_w * 20 / 100).clamp(14, 22);
            let center_w = (inner_w * 38 / 100).clamp(22, 36);
            let preview_w = inner_w.saturating_sub(parent_w + center_w + 2);
            (parent_w, center_w, preview_w)
        } else {
            let center_w = (inner_w * 48 / 100).max(16);
            let preview_w = inner_w.saturating_sub(center_w + 1);
            (0, center_w, preview_w)
        };
        canvas.hits.nav_center_x = bx + 1 + if parent_w > 0 { parent_w as u16 + 1 } else { 0 };
        canvas.hits.nav_preview_x = canvas.hits.nav_center_x + center_w as u16 + 1;
        let body_h = usize::from(box_h.saturating_sub(3)).max(1);
        let visible = Vec::<usize>::from(NavigatorListing::from(nav));
        let total = visible.len();
        let scroll = if total <= body_h {
            0
        } else {
            let mut scroll = nav.scroll.min(total.saturating_sub(body_h));
            if nav.selected < scroll {
                scroll = nav.selected;
            } else if nav.selected >= scroll + body_h {
                scroll = nav.selected + 1 - body_h;
            }
            scroll
        };
        () = <()>::from(NavigatorFooterCanvas {
            out: canvas.out,
            rect,
            theme: canvas.theme,
            nav,
            inner_w,
            total: 0,
        });
        () = <()>::from(NavigatorColumnCanvas {
            out: canvas.out,
            rect,
            theme: canvas.theme,
            nav,
            widths: (parent_w, center_w, preview_w),
            body_h,
            visible: &visible,
            scroll,
            hits: canvas.hits,
        });
        () = <()>::from(&mut NavigatorFooterCanvas {
            out: canvas.out,
            rect,
            theme: canvas.theme,
            nav,
            inner_w,
            total,
        });
    }
}

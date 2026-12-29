//! Video frames change pixels, not layout. During prepaint the content view
//! records the scrolled slot and clip. PlayerWindow paints this sibling
//! underneath the cached controls, without invalidating the whole playlist.
use super::*;
use crate::{canvas_video::Picture, video::Surface};
use tokio::sync::{mpsc, oneshot};

#[derive(Clone, Copy, Default)]
struct Placement {
    backdrop: Option<(Bounds<Pixels>, Background)>,
    frame: Option<(Bounds<Pixels>, Bounds<Pixels>)>,
}

pub(super) struct VideoLayer {
    picture: Option<Picture>,
    surface: Surface,
    placement: Rc<Cell<Placement>>,
    presented: Rc<Cell<Option<oneshot::Sender<()>>>>,
    episode: bool,
    pub closed: bool,
    _reader: Task<()>,
}

impl VideoLayer {
    pub fn new(mut input: mpsc::Receiver<Picture>, episode: bool, cx: &mut Cx) -> Entity<Self> {
        let parent = cx.entity_id();
        cx.new(|cx: &mut Context<Self>| {
            let reader = cx.spawn(async move |view, cx| {
                while let Some(picture) = input.recv().await {
                    let (ack, presented) = oneshot::channel();
                    let result = view.update(cx, |s, cx| {
                        if s.picture.is_none() {
                            App::notify(cx, parent);
                        }
                        s.picture = Some(picture);
                        s.presented.set(Some(ack));
                        cx.notify();
                    });
                    // Stop pulling frames when the window stops drawing.
                    // Canvas conversion pauses and live video drops late frames.
                    if result.is_err() || presented.await.is_err() {
                        return;
                    }
                }
                let _ = view.update(cx, |s, cx| {
                    s.closed = true;
                    App::notify(cx, parent);
                });
            });
            Self {
                picture: None,
                surface: Default::default(),
                placement: Default::default(),
                presented: Default::default(),
                episode,
                closed: false,
                _reader: reader,
            }
        })
    }

    // A card can outlive a video frame in the GPUI atlas. Copy a single
    // small still under its own image ID, independently of frame retirement.
    pub fn poster(&self) -> Option<Picture> {
        let picture = self.picture.as_ref()?;
        let size = picture.size(0);
        let (w, h) = (u32::from(size.width), u32::from(size.height));
        let raw = picture.as_bytes(0)?;
        if w <= 568 && h <= 320 {
            return crate::video::picture(w, h, raw.to_vec()).ok();
        }
        let src = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(w, h, raw)?;
        let scale = (568. / w as f32).min(320. / h as f32);
        let thumb = image::imageops::resize(
            &src,
            (w as f32 * scale).round().max(1.) as u32,
            (h as f32 * scale).round().max(1.) as u32,
            image::imageops::FilterType::Nearest,
        );
        crate::video::picture(thumb.width(), thumb.height(), thumb.into_raw()).ok()
    }

    pub fn ready(&self) -> bool {
        self.picture.is_some() && !self.closed
    }

    pub fn reset(&mut self, keep: bool, window: &Window) {
        self.placement.set(Placement::default());
        if !keep || self.closed {
            self.surface.present(None, window);
            self.picture = None;
        }
    }

    pub fn slot(&self) -> Div {
        let placement = self.placement.clone();
        let episode = self.episode;
        div()
            .size_full()
            .debug_selector(move || {
                if episode {
                    "episode-frame".into()
                } else {
                    "canvas-video".into()
                }
            })
            .child(
                canvas(
                    move |bounds, w, _| {
                        let mut layout = placement.get();
                        layout.frame = Some((bounds, w.content_mask().bounds));
                        placement.set(layout);
                    },
                    |_, _, _, _| (),
                )
                .size_full(),
            )
    }

    pub fn backdrop(&self, background: Background) -> impl IntoElement + use<> {
        let placement = self.placement.clone();
        canvas(
            move |bounds, _, _| {
                let mut layout = placement.get();
                layout.backdrop = Some((bounds, background));
                placement.set(layout);
            },
            |_, _, _, _| (),
        )
        .absolute()
        .inset_0()
    }

    pub fn has_image(&self) -> bool {
        self.picture.is_some()
    }
}

impl Render for VideoLayer {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let replacing = self.surface.has_image();
        self.surface.present(self.picture.as_ref(), window);
        let placement = self.placement.clone();
        let presented = self.presented.clone();
        let picture = self.picture.clone();
        let episode = self.episode;
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let layout = placement.get();
                if let Some((bounds, background)) = layout.backdrop {
                    window.paint_quad(fill(bounds, background).corner_radii(px(PANEL_RADIUS)));
                }
                if let Some((bounds, mask)) = layout.frame
                    && !bounds.is_empty()
                    && bounds.intersects(&mask)
                    && let Some(picture) = picture
                {
                    window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
                        let bounds = if episode {
                            window.paint_quad(fill(bounds, rgb(0)).corner_radii(px(PANEL_RADIUS)));
                            ObjectFit::Contain.get_bounds(bounds, picture.size(0))
                        } else {
                            bounds
                        };
                        let _ = window.paint_image(
                            bounds,
                            Corners::all(px(PANEL_RADIUS)),
                            picture,
                            0,
                            false,
                        );
                    });
                    if let Some(ack) = presented.take() {
                        // The first upload has nothing to retire. Further
                        // uploads must not outrun the window's frame callbacks.
                        if replacing {
                            window.on_next_frame(move |_, _| {
                                let _ = ack.send(());
                            });
                        } else {
                            let _ = ack.send(());
                        }
                    }
                }
            },
        )
        .size_full()
    }
}

impl Spot {
    pub(super) fn ready_video(&self, cx: &App) -> Option<&Entity<VideoLayer>> {
        self.episode_video
            .as_ref()
            .map(|video| &video.frames)
            .or_else(|| self.canvas_view.as_ref().map(|video| &video.frames))
            .filter(|layer| layer.read(cx).ready())
    }
}

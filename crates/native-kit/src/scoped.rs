//! The element behind the wrappers rows and cards are made of (tooltips,
//! hover cards, menus, tiles), drawn many times over on every scroll frame.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    App, Bounds, DispatchPhase, Div, Element, ElementId, GlobalElementId, Hitbox,
    InspectorElementId, LayoutId, MouseExitEvent, MouseMoveEvent, Pixels, Window,
};

type HoverFn = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// The place an element was last drawn at, kept in its state.
pub(crate) type Place = Rc<Cell<Option<Bounds<Pixels>>>>;

/// A `div` whose id only scopes its children's ids, as `div().id(..)` does,
/// without an element state of its own: gpui would look that up in every
/// phase of every frame, and add press listeners that redraw the window. It
/// measures itself and reports hovering instead, keeping both in the
/// wrapper's one state, with no measuring child to lay out.
pub(crate) struct Scoped {
    /// Ids around `id`, outermost first ([`Self::within`]).
    outer: Option<[&'static str; 2]>,
    id: ElementId,
    inner: Div,
    place: Option<(Place, bool)>,
    hover: Option<(Rc<Cell<bool>>, HoverFn)>,
}

impl Scoped {
    pub(crate) fn new(id: ElementId, inner: Div) -> Self {
        Self {
            outer: None,
            id,
            inner,
            place: None,
            hover: None,
        }
    }

    /// Two more ids around this one: stands in for an element inside two
    /// components (which scope their children by type name).
    pub(crate) fn within(mut self, outer: [&'static str; 2]) -> Self {
        self.outer = Some(outer);
        self
    }

    /// Writes the bounds into `place`. With `wanted`, something waits for
    /// them: the first ones ask for another frame.
    pub(crate) fn measure(mut self, place: Place, wanted: bool) -> Self {
        self.place = Some((place, wanted));
        self
    }

    /// `on_hover`, with the last reported state kept in `was`. The inner
    /// `div` needs a listener or a focus handle (it reads that hitbox).
    pub(crate) fn on_hover(
        mut self,
        was: Rc<Cell<bool>>,
        f: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.hover = Some((was, Rc::new(f)));
        self
    }
}

fn scope<R>(
    outer: Option<[&'static str; 2]>,
    id: &ElementId,
    window: &mut Window,
    f: impl FnOnce(&mut Window) -> R,
) -> R {
    match outer {
        Some([a, b]) => window.with_id(a, |window| {
            window.with_id(b, |window| window.with_id(id.clone(), f))
        }),
        None => window.with_id(id.clone(), f),
    }
}

/// gpui's own `on_hover`: checked when painted (the element may have moved
/// under a resting pointer), on each move, and when the pointer leaves the
/// window.
fn watch_hover(
    hitbox: &Hitbox,
    was: Rc<Cell<bool>>,
    listener: HoverFn,
    window: &mut Window,
    cx: &mut App,
) {
    let hovered = !cx.has_active_drag() && hitbox.is_hovered(window);
    let changed = hovered != was.get();
    let update = move |hovered: bool, window: &mut Window, cx: &mut App| {
        if was.replace(hovered) != hovered {
            listener(hovered, window, cx);
        }
    };
    if changed {
        let update = update.clone();
        window.defer(cx, move |window, cx| update(hovered, window, cx));
    }
    window.on_mouse_event({
        let update = update.clone();
        let hitbox = hitbox.clone();
        move |_: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble {
                let hovered = !cx.has_active_drag() && hitbox.is_hovered(window);
                update(hovered, window, cx);
            }
        }
    });
    window.on_mouse_event(move |_: &MouseExitEvent, phase, window, cx| {
        if phase == DispatchPhase::Bubble {
            update(false, window, cx);
        }
    });
}

impl Element for Scoped {
    type RequestLayoutState = <Div as Element>::RequestLayoutState;
    type PrepaintState = Option<Hitbox>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let inner = &mut self.inner;
        scope(self.outer, &self.id, window, |window| {
            inner.request_layout(None, None, window, cx)
        })
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Hitbox> {
        if let Some((place, wanted)) = &self.place {
            if place.replace(Some(bounds)).is_none() && *wanted {
                window.request_animation_frame();
            }
        }
        let inner = &mut self.inner;
        scope(self.outer, &self.id, window, |window| {
            inner.prepaint(None, None, bounds, layout, window, cx)
        })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        hitbox: &mut Option<Hitbox>,
        window: &mut Window,
        cx: &mut App,
    ) {
        // Before the children, as a `div` does: theirs then run first.
        if let (Some((was, listener)), Some(hitbox)) = (self.hover.take(), hitbox.as_ref()) {
            watch_hover(hitbox, was, listener, window, cx);
        }
        let inner = &mut self.inner;
        scope(self.outer, &self.id, window, |window| {
            inner.paint(None, None, bounds, layout, hitbox, window, cx)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui::{
        div, point, prelude::*, px, Context, EntityId, Modifiers, MouseButton, Render,
        TestAppContext, VisualTestContext,
    };

    use super::*;

    /// Notes the state its child id names, which must not depend on whether
    /// a `div` or a [`Scoped`] holds the id.
    #[derive(IntoElement)]
    struct Child(Rc<RefCell<Vec<EntityId>>>);

    impl RenderOnce for Child {
        fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
            let state = window.use_keyed_state("state", cx, |_, _| ());
            self.0.borrow_mut().push(state.entity_id());
            div().size(px(20.))
        }
    }

    struct Page {
        scoped: bool,
        ids: Rc<RefCell<Vec<EntityId>>>,
        hovers: Rc<RefCell<Vec<bool>>>,
        was: Rc<Cell<bool>>,
        place: Place,
    }

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let child = Child(self.ids.clone());
            let hovers = self.hovers.clone();
            div().size_full().p(px(10.)).child(if self.scoped {
                Scoped::new(
                    "wrapper".into(),
                    div()
                        .size(px(40.))
                        .on_mouse_down(MouseButton::Right, |_, _, _| {})
                        .child(child),
                )
                .measure(self.place.clone(), false)
                .on_hover(self.was.clone(), move |hovered, _, _| {
                    hovers.borrow_mut().push(hovered)
                })
                .into_any_element()
            } else {
                div()
                    .id("wrapper")
                    .size(px(40.))
                    .child(child)
                    .into_any_element()
            })
        }
    }

    fn frame(cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
    }

    #[gpui::test]
    fn it_scopes_measures_and_hovers_like_a_div(cx: &mut TestAppContext) {
        let (page, cx) = cx.add_window_view(|_, _| Page {
            scoped: true,
            ids: Rc::default(),
            hovers: Rc::default(),
            was: Rc::default(),
            place: Rc::default(),
        });
        frame(cx);
        let (ids, hovers, place) = page.read_with(cx, |page, _| {
            (page.ids.clone(), page.hovers.clone(), page.place.clone())
        });
        let bounds = place.get().expect("measured");
        assert_eq!(bounds.origin, point(px(10.), px(10.)));
        assert_eq!(bounds.size, gpui::size(px(40.), px(40.)));

        for x in [30., 32., 200., 210.] {
            cx.simulate_mouse_move(point(px(x), px(30.)), None, Modifiers::default());
            frame(cx);
        }
        assert_eq!(*hovers.borrow(), [true, false]);

        page.update(cx, |page, cx| {
            page.scoped = false;
            cx.notify();
        });
        frame(cx);
        let ids = ids.borrow();
        assert!(
            ids.iter().all(|id| id == &ids[0]),
            "the child kept its state"
        );
    }
}

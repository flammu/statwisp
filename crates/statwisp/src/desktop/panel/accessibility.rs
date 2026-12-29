use super::{Command, Edit, Rect, Scroll};
use accesskit::{Action, Affine, Live, Node, NodeId, Role, Tree, TreeId, TreeUpdate};
use statwisp::settings::Metric;
use winit::dpi::LogicalSize;

pub(in crate::desktop) const ROOT: NodeId = NodeId(0);

#[derive(PartialEq)]
enum Identity {
    Control(Command),
    Interface(Box<str>),
    Reading(Metric),
    Line(usize),
    Notice,
}

pub(in crate::desktop) struct Semantics {
    identities: Vec<Identity>,
    bindings: Vec<(NodeId, Command)>,
    nodes: Vec<(NodeId, Node)>,
    pub root: Node,
    pub context_menu: bool,
}

fn bounds(Rect(x, y, w, h): Rect) -> accesskit::Rect {
    accesskit::Rect::new(x.into(), y.into(), (x + w).into(), (y + h).into())
}

impl Semantics {
    pub fn new() -> Self {
        Self {
            identities: Vec::new(),
            bindings: Vec::new(),
            nodes: Vec::new(),
            root: Node::new(Role::Window),
            context_menu: false,
        }
    }

    pub fn begin(&mut self) {
        self.bindings.clear();
        self.context_menu = false;
    }

    fn id(&mut self, identity: Identity) -> NodeId {
        // Never recycle a removed control's ID for another action in this window.
        let index = self
            .identities
            .iter()
            .position(|id| *id == identity)
            .unwrap_or_else(|| {
                self.identities.push(identity);
                self.identities.len() - 1
            });
        NodeId(index as u64 + 1)
    }

    fn push(&mut self, id: NodeId, node: Node) {
        self.nodes.push((id, node));
        self.root.push_child(id);
    }

    pub fn button(
        &mut self,
        rect: Rect,
        label: &str,
        command: Command,
        enabled: bool,
        describe: impl FnOnce(&mut Node),
    ) {
        let id = self.id(match command {
            Command::Edit(Edit::Interface(_)) => Identity::Interface(label.into()),
            _ => Identity::Control(command),
        });
        let mut node = Node::new(Role::Button);
        node.set_bounds(bounds(rect));
        node.set_label(label);
        if enabled {
            node.add_action(Action::Focus);
            node.add_action(Action::Click);
            self.bindings.push((id, command));
        } else {
            node.set_disabled();
        }
        describe(&mut node);
        self.push(id, node);
    }

    pub fn reading(
        &mut self,
        rect: Rect,
        metric: Metric,
        view: &super::View,
        settings: &super::Settings,
    ) {
        let name = super::metrics::name(metric);
        let value = match view.availability(metric) {
            statwisp::view::Availability::Available => format!("{name} {}", view.meter(metric)),
            state => {
                let reason = super::metrics::status(state, settings.draft().language.labels());
                format!("{name} {reason}")
            }
        };
        let id = self.id(Identity::Reading(metric));
        let mut node = Node::new(Role::Label);
        node.set_bounds(bounds(rect));
        node.set_value(value);
        self.push(id, node);
    }

    pub fn line(&mut self, index: usize, rect: Rect, value: impl Into<Box<str>>) {
        let id = self.id(Identity::Line(index));
        let mut node = Node::new(Role::Label);
        node.set_bounds(bounds(rect));
        node.set_value(value);
        self.push(id, node);
    }

    pub fn notice(&mut self, rect: Rect, label: &str) {
        let id = self.id(Identity::Notice);
        let mut node = Node::new(Role::Status);
        node.set_bounds(bounds(rect));
        node.set_label(label);
        node.set_live(Live::Polite);
        self.push(id, node);
    }

    pub fn progress(&mut self, rect: Rect, label: &str, percent: u8) {
        let id = self.id(Identity::Notice);
        let mut node = Node::new(Role::ProgressIndicator);
        node.set_bounds(bounds(rect));
        node.set_label(label);
        node.set_numeric_value(f64::from(percent));
        node.set_min_numeric_value(0.);
        node.set_max_numeric_value(100.);
        self.push(id, node);
    }

    pub fn command(&self, id: NodeId) -> Option<Command> {
        self.bindings
            .iter()
            .find(|(key, _)| *key == id)
            .map(|(_, cmd)| *cmd)
    }

    pub fn finish(
        &mut self,
        size: LogicalSize<u32>,
        scale: f64,
        focus: Option<Command>,
        scroll: Scroll,
    ) -> TreeUpdate {
        let mut root = std::mem::replace(&mut self.root, Node::new(Role::Window));
        root.set_bounds(accesskit::Rect::new(
            0.,
            0.,
            size.width.into(),
            size.height.into(),
        ));
        root.set_transform(Affine::scale(scale));
        if self.context_menu {
            root.add_action(Action::ShowContextMenu);
        }
        if scroll.limit() > 0 {
            root.set_scroll_y_min(0.);
            root.set_scroll_y_max(scroll.limit() as f64 * Scroll::ROW_HEIGHT);
            root.set_scroll_y(scroll.first as f64 * Scroll::ROW_HEIGHT);
            if scroll.first > 0 {
                root.add_action(Action::ScrollUp);
            }
            if scroll.first < scroll.limit() {
                root.add_action(Action::ScrollDown);
            }
        }
        self.nodes.push((ROOT, root));
        let focus = self
            .bindings
            .iter()
            .find(|(_, cmd)| Some(*cmd) == focus)
            .map_or(ROOT, |(id, _)| *id);
        TreeUpdate {
            nodes: std::mem::take(&mut self.nodes),
            tree: Some(Tree::new(ROOT)),
            tree_id: TreeId::ROOT,
            focus,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::panel::{Frame, MetricEdit, Palette};
    use statwisp::{
        runtime::Reading,
        settings::{Draft, Settings},
        view::View,
    };

    #[test]
    fn metric_focus_follows_the_reading_and_retires_previous_actions() {
        use MetricEdit::{Add, Move, Remove};
        let settings = Settings::defaults().expect("valid defaults");
        let mut draft = settings.draft().clone();
        draft.metrics = vec![Metric::Cpu, Metric::Ram];
        let view = View::from_reading(&Reading::Paused);
        let mut frame = Frame {
            size: LogicalSize::new(320, 224),
            access: Some(Box::new(Semantics::new())),
            ..Frame::default()
        };
        let draw = |frame: &mut Frame, draft: &Draft, expected: Option<MetricEdit>| {
            frame.hits.clear();
            frame.paint.clear();
            let tree = frame.access.as_mut().expect("active accessibility");
            let previous = tree
                .bindings
                .iter()
                .find(|(_, c)| Some(*c) == frame.focus)
                .copied();
            tree.begin();
            frame.metrics(&Palette::CLASSIC, draft, None, &view);
            let tree = frame.access.as_mut().expect("active accessibility");
            let update = tree.finish(frame.size, 1., frame.focus, frame.scroll);
            assert!(frame.focus == expected.map(Command::Metric));
            assert!(tree.command(update.focus) == frame.focus);
            assert_eq!(update.focus == ROOT, expected.is_none());
            if let Some((old_id, old_command)) = previous
                && Some(old_command) != frame.focus
            {
                assert!(tree.command(old_id).is_none());
            }
            update.focus
        };
        let metric = Metric::Write;
        frame.focus = Some(Command::Metric(Add(metric)));
        let add = draw(&mut frame, &draft, Some(Add(metric)));
        let bottom = frame.scroll.first;
        Add(metric).apply(&mut draft.metrics);
        let remove = draw(&mut frame, &draft, Some(Remove(metric)));
        assert_ne!(add, remove);
        assert!(frame.scroll.first < bottom);
        Remove(metric).apply(&mut draft.metrics);
        assert_eq!(draw(&mut frame, &draft, Some(Add(metric))), add);
        assert_eq!(frame.scroll.first, bottom);

        let metric = Metric::Ram;
        frame.focus = Some(Command::Metric(Move(metric, -1)));
        let up = draw(&mut frame, &draft, Some(Move(metric, -1)));
        Move(metric, -1).apply(&mut draft.metrics);
        assert_ne!(draw(&mut frame, &draft, Some(Move(metric, 1))), up);
        Move(metric, 1).apply(&mut draft.metrics);
        assert_eq!(draw(&mut frame, &draft, Some(Move(metric, -1))), up);
        frame.focus = Some(Command::Metric(Remove(metric)));
        draw(&mut frame, &draft, Some(Remove(metric)));
        draft.metrics = vec![metric];
        draw(&mut frame, &draft, None);

        frame.scroll.shift(isize::MAX);
        Add(Metric::Write).apply(&mut draft.metrics);
        draw(&mut frame, &draft, None);
        assert_eq!(frame.scroll.first, bottom);
    }

    #[test]
    fn offscreen_metrics_leave_tab_order_intact_but_revoke_accessible_actions() {
        let settings = Settings::defaults().expect("valid defaults");
        let palette = &Palette::CLASSIC;
        let view = View::from_reading(&Reading::Waiting);
        let command = Command::Metric(MetricEdit::Move(Metric::Download, 1));
        let mut access = Box::new(Semantics::new());
        let mut scroll = Scroll::default();
        let mut id = ROOT;
        for delta in [0, isize::MAX, isize::MIN] {
            scroll.shift(delta);
            access.begin();
            let mut frame = Frame {
                size: LogicalSize::new(320, 224),
                scroll,
                access: Some(access),
                ..Frame::default()
            };
            frame.metrics(palette, settings.draft(), None, &view);
            scroll = frame.scroll;
            access = frame.access.expect("active accessibility");
            let update = access.finish(frame.size, 1.5, Some(command), scroll);
            let target = frame
                .hits
                .iter()
                .find(|h| h.command == command)
                .expect("tab target");
            if delta == 0 {
                id = update.focus;
                assert_ne!(id, ROOT);
            }
            let visible = delta != isize::MAX;
            assert_eq!(target.rect.is_some(), visible);
            assert_eq!(update.focus, if visible { id } else { ROOT });
            assert!(access.command(id) == visible.then_some(command));
            for (_, node) in update.nodes {
                let rect = node.bounds().expect("screen bounds");
                assert!(rect.x0 >= 0. && rect.x1 <= 320. && rect.width() > 0.);
                assert!(rect.y0 >= 0. && rect.y1 <= 224. && rect.height() > 0.);
            }
        }
    }
}

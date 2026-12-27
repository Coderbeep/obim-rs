//! Search the projection, so matches point at cards and edges rather than
//! JSON syntax. Never open off-screen files to run a query.
use super::*;

pub(super) struct Find {
    pub field: Entity<PlainTextEditor>,
    pub matches: Vec<Item>,
    pub index: usize,
    _watch: Subscription,
}

impl Scene {
    pub fn matches(&self, query: &str) -> Vec<Item> {
        let query = query.trim();
        if query.is_empty() || query.len() > 4096 {
            return Vec::new();
        }
        let Ok(pattern) = regex::RegexBuilder::new(&regex::escape(query))
            .case_insensitive(true)
            .build()
        else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for (i, n) in self.nodes.iter().enumerate() {
            let yes = match &n.content {
                Content::Text(value) | Content::Link(value) | Content::Unknown(value) => {
                    pattern.is_match(value)
                }
                Content::Group {
                    label, background, ..
                } => {
                    pattern.is_match(label)
                        || background.as_deref().is_some_and(|s| pattern.is_match(s))
                }
                Content::File { path, subpath } => {
                    pattern.is_match(path)
                        || subpath.as_deref().is_some_and(|s| pattern.is_match(s))
                }
            };
            if yes {
                found.push(Item::Node(i));
            }
        }
        for (i, e) in self.edges.iter().enumerate() {
            if e.label.as_deref().is_some_and(|s| pattern.is_match(s))
                && self.endpoints(i).is_some()
            {
                found.push(Item::Edge(i));
            }
        }
        found
    }
}

impl Board {
    pub(super) fn find(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.cancel_gesture();
        self.help = false;
        if let Some(search) = &self.find {
            search.field.update(cx, |field, cx| {
                field.focus(w, cx);
                field.menu_key("cmd-a", w, cx);
            });
            return;
        }
        let field = cx.new(|cx| {
            let mut field = PlainTextEditor::single_line(
                "",
                "Find on canvas",
                "Find on canvas",
                Some(self.palette.dark()),
                w,
                cx,
            );
            field.set_host_handles_escape(true);
            field
        });
        let mut last = field.read(cx).input.session.snapshot().revision;
        let watch = cx.observe(&field, move |b, field, cx| {
            let Some(search) = b.find.as_mut().filter(|s| s.field == field) else {
                return;
            };
            let revision = field.read(cx).input.session.snapshot().revision;
            if last == revision {
                return;
            }
            last = revision;
            search.matches = b.scene.matches(&field.read(cx).input.text());
            search.index = 0;
            b.reveal_match(0, cx);
        });
        self.find = Some(Find {
            field: field.clone(),
            index: 0,
            matches: Vec::new(),
            _watch: watch,
        });
        w.focus(&field.focus_handle(cx), cx);
        cx.notify();
    }

    pub(super) fn reveal_match(&mut self, step: isize, cx: &mut Context<Self>) {
        self.clear_selection();
        cx.notify();
        let Some(search) = self.find.as_mut().filter(|s| !s.matches.is_empty()) else {
            return;
        };
        let count = search.matches.len() as isize;
        search.index = (search.index as isize + step).rem_euclid(count) as usize;
        match search.matches[search.index] {
            Item::Node(i) => {
                self.selected.insert(i);
                let r = self.scene.nodes[i].rect;
                self.camera.center = r.center();
                if self.camera.zoom < 0.5 || !self.camera.visible().contains(r.min) {
                    self.camera.fit(Some(r), true);
                }
            }
            Item::Edge(i) => {
                self.edge = Some(i);
                if let Some(curve) = self.curve(i) {
                    self.camera.center = curve.at(0.5);
                }
                self.camera.zoom = self.camera.zoom.max(0.65);
            }
        }
    }
}

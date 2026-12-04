use eframe::egui::{self, Color32, RichText};

pub struct SplitClock {
    parts: [String; 3],
    active: usize,
}

impl SplitClock {
    pub fn new(seconds: u32) -> Self {
        let mut clock = Self {
            parts: Default::default(),
            active: 2,
        };
        clock.set(seconds);
        clock
    }

    pub fn seconds(&self) -> Option<u32> {
        let hours = self.parts[0].parse::<u32>().ok()?;
        let minutes = self.parts[1].parse::<u32>().ok()?;
        let seconds = self.parts[2].parse::<u32>().ok()?;
        (hours <= 9999 && minutes < 60 && seconds < 60)
            .then(|| hours * 3600 + minutes * 60 + seconds)
    }

    fn set(&mut self, seconds: u32) {
        self.parts = [
            format!("{:02}", seconds / 3600),
            format!("{:02}", seconds / 60 % 60),
            format!("{:02}", seconds % 60),
        ];
    }

    pub fn timestamp(&self) -> String {
        self.parts.join(":")
    }

    pub fn follow_from(&mut self, from: &Self) {
        if let (Some(start), Some(end)) = (from.seconds(), self.seconds()) {
            if end == 0 || end < start {
                self.set(start);
            }
        }
    }

    pub fn range_error(&self, to: &Self) -> Option<&'static str> {
        match (self.seconds(), to.seconds()) {
            (Some(from), Some(to)) if to > from => None,
            (Some(_), Some(_)) => Some("To must be later than From."),
            _ => Some("Enter both split times as HH:MM:SS."),
        }
    }

    fn step(&mut self, part: usize, direction: i32) {
        if let Some(current) = self.seconds() {
            let amount = direction * [3600, 60, 1][part];
            self.set(current.saturating_add_signed(amount).min(35_999_999));
        }
    }

    pub fn draw(&mut self, ui: &mut egui::Ui, id: &str, surface: Color32, border: Color32) -> bool {
        let before = self.timestamp();
        egui::Frame::new()
            .fill(surface)
            .stroke(egui::Stroke::new(1.0, border))
            .corner_radius(5)
            .inner_margin(egui::Margin::symmetric(4, 1))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 1.0;
                    for (index, section) in ["hours", "minutes", "seconds"].iter().enumerate() {
                        if index != 0 {
                            ui.label(RichText::new(":").monospace());
                        }
                        let width = if index == 0 && self.parts[0].len() > 2 {
                            36.0
                        } else {
                            20.0
                        };
                        let field = ui
                            .add_sized(
                                [width, 24.0],
                                egui::TextEdit::singleline(&mut self.parts[index])
                                    .id_salt((id, index))
                                    .font(egui::TextStyle::Monospace)
                                    .char_limit(if index == 0 { 4 } else { 2 })
                                    .desired_width(width)
                                    .margin(1)
                                    .horizontal_align(egui::Align::Center)
                                    .vertical_align(egui::Align::Center)
                                    .frame(egui::Frame::NONE),
                            )
                            .on_hover_text(format!(
                                "{id} {section} · use the mouse wheel or arrow keys"
                            ));
                        if field.has_focus() {
                            self.active = index;
                        }
                        let wheel = if field.hovered() {
                            ui.input(|input| {
                                input.events.iter().find_map(|event| match event {
                                    egui::Event::MouseWheel { delta, .. } if delta.y != 0.0 => {
                                        Some(if delta.y > 0.0 { 1 } else { -1 })
                                    }
                                    _ => None,
                                })
                            })
                            .unwrap_or(0)
                        } else {
                            0
                        };
                        let key = if field.has_focus() {
                            ui.input_mut(|input| {
                                i32::from(
                                    input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                                ) - i32::from(
                                    input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                                )
                            })
                        } else {
                            0
                        };
                        if field.changed() {
                            self.parts[index].retain(|character| character.is_ascii_digit());
                        }
                        if wheel != 0 || key != 0 {
                            self.active = index;
                            self.step(index, if wheel != 0 { wheel } else { key });
                        } else if field.lost_focus() {
                            if let Some(value) = self.seconds() {
                                self.set(value);
                            }
                        }
                    }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for (up, direction) in [(true, 1), (false, -1)] {
                            let (rect, response) = ui
                                .allocate_exact_size(egui::vec2(12.0, 11.0), egui::Sense::click());
                            let color = ui.visuals().text_color();
                            super::paint_triangle(
                                ui,
                                rect.center(),
                                if up {
                                    super::Triangle::Up
                                } else {
                                    super::Triangle::Down
                                },
                                color,
                            );
                            if response.clicked() {
                                self.step(self.active, direction);
                            }
                        }
                    });
                });
            });
        before != self.timestamp()
    }
}

#[cfg(test)]
mod tests {
    use super::SplitClock;

    #[test]
    fn wheel_steps_the_selected_segment_and_carries() {
        let mut clock = SplitClock::new(3599);
        clock.step(2, 1);
        assert_eq!(clock.timestamp(), "01:00:00");
        clock.step(1, -1);
        assert_eq!(clock.timestamp(), "00:59:00");
        clock.step(0, -1);
        assert_eq!(clock.timestamp(), "00:00:00");
    }

    #[test]
    fn rejects_equal_reversed_and_invalid_ranges() {
        let from = SplitClock::new(600);
        assert!(from.range_error(&SplitClock::new(601)).is_none());
        assert_eq!(
            from.range_error(&SplitClock::new(300)),
            Some("To must be later than From.")
        );
        assert_eq!(
            from.range_error(&SplitClock::new(600)),
            Some("To must be later than From.")
        );
        let mut malformed = SplitClock::new(601);
        malformed.parts[1].clear();
        assert_eq!(
            from.range_error(&malformed),
            Some("Enter both split times as HH:MM:SS.")
        );
    }

    #[test]
    fn to_follows_from_only_when_needed() {
        let mut to = SplitClock::new(300);
        to.follow_from(&SplitClock::new(180));
        assert_eq!(to.timestamp(), "00:05:00");
        to.follow_from(&SplitClock::new(600));
        assert_eq!(to.timestamp(), "00:10:00");
        to.step(1, 1);
        assert_eq!(to.timestamp(), "00:11:00");
    }
}

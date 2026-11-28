use crate::{
    experiment::{export_csv, run_series, Experiment, Summary},
    model::{generate, simulate, Discipline, Duration, Flow, Run, Settings, MEASURES},
    visuals::{
        self, card, display, draw_chart, draw_warehouse, format_number, primary, Line, AMBER, MUTED,
    },
};
use eframe::egui::{self, Color32, RichText, Ui};
use std::{
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Run,
    Series,
}

#[derive(Clone, Copy, PartialEq)]
enum Moment {
    Arrival,
    Start,
    Finish,
}

enum Message {
    Progress(usize, usize),
    Run(Run, Settings),
    Series(Vec<Summary>),
    Error(String),
}

struct Form {
    rate: String,
    shift: String,
    capacity: String,
    mean: String,
    seed: String,
    flow: Flow,
    duration: Duration,
    discipline: Discipline,
}

impl Form {
    fn read(&self, rate: f64) -> Result<Settings, String> {
        let settings = Settings {
            rate,
            shift: parse_number(&self.shift, "Смена")?,
            capacity: parse_integer(&self.capacity, "Мест в очереди")?,
            mean: parse_number(&self.mean, "Среднее время проверки")?,
            seed: parse_integer(&self.seed, "Зерно")?,
            flow: self.flow,
            duration: self.duration,
            discipline: self.discipline,
        };
        settings.validate()?;
        Ok(settings)
    }
}

impl Default for Form {
    fn default() -> Self {
        let base = Settings::default();
        Self {
            rate: format_number(base.rate),
            shift: format_number(base.shift),
            capacity: base.capacity.to_string(),
            mean: format_number(base.mean),
            seed: base.seed.to_string(),
            flow: base.flow,
            duration: base.duration,
            discipline: base.discipline,
        }
    }
}

pub struct WarehouseApp {
    page: Page,
    form: Form,
    run: Option<(Run, Settings)>,
    queue_plot: Vec<Line>,
    summary: Vec<Summary>,
    summary_plot: Vec<Line>,
    focus: Option<usize>,
    moment: Moment,
    rates: String,
    repeats: String,
    flows: [bool; 2],
    durations: [bool; 2],
    receiver: Option<Receiver<Message>>,
    progress: f32,
    status: String,
    error: bool,
}

impl Default for WarehouseApp {
    fn default() -> Self {
        Self {
            page: Page::Run,
            form: Form::default(),
            run: None,
            queue_plot: Vec::new(),
            summary: Vec::new(),
            summary_plot: Vec::new(),
            focus: None,
            moment: Moment::Arrival,
            rates: "4\n8\n12\n16\n20".into(),
            repeats: "20".into(),
            flows: [true; 2],
            durations: [true; 2],
            receiver: None,
            progress: 0.0,
            status: "Готово к запуску".into(),
            error: false,
        }
    }
}

impl WarehouseApp {
    pub fn new(context: &eframe::CreationContext<'_>) -> Self {
        visuals::theme(&context.egui_ctx);
        Self::default()
    }

    fn status(&mut self, text: impl Into<String>, error: bool) {
        self.status = text.into();
        self.error = error;
    }

    fn launch(
        &mut self,
        context: &egui::Context,
        name: &'static str,
        work: impl FnOnce(&dyn Fn(Message)) -> Message + Send + 'static,
    ) {
        let ctx = context.clone();
        let (sender, receiver) = mpsc::channel();
        let result = thread::Builder::new().name(name.into()).spawn(move || {
            let send = |message| {
                let _ = sender.send(message);
                ctx.request_repaint();
            };
            send(work(&send));
        });
        match result {
            Ok(_) => {
                self.receiver = Some(receiver);
                self.progress = 0.0;
                self.status("Выполняется расчёт…", false);
            }
            Err(error) => self.status(format!("Не удалось запустить расчёт. {error}"), true),
        }
    }

    fn start_run(&mut self, ctx: &egui::Context) {
        let settings =
            parse_number(&self.form.rate, "Интенсивность").and_then(|rate| self.form.read(rate));
        let settings = match settings {
            Ok(settings) => settings,
            Err(error) => {
                self.status(error, true);
                return;
            }
        };
        self.launch(ctx, "one simulated shift", move |_| {
            match generate(settings) {
                Ok(parts) => Message::Run(simulate(&parts, settings, true), settings),
                Err(error) => Message::Error(error),
            }
        });
    }

    fn read_series(&self) -> Result<Experiment, String> {
        let settings = self.form.read(0.0)?;
        let mut rates = self
            .rates
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| parse_number(line, "Интенсивность серии"))
            .collect::<Result<Vec<_>, _>>()?;
        rates.sort_by(f64::total_cmp);
        rates.dedup();
        let experiment = Experiment {
            settings,
            rates,
            repeats: parse_integer(&self.repeats, "Повторов")?,
            flows: Flow::ALL
                .iter()
                .copied()
                .zip(self.flows)
                .filter_map(|(flow, enabled)| enabled.then_some(flow))
                .collect(),
            durations: Duration::ALL
                .iter()
                .copied()
                .zip(self.durations)
                .filter_map(|(duration, enabled)| enabled.then_some(duration))
                .collect(),
        };
        experiment.validate()?;
        Ok(experiment)
    }

    fn start_series(&mut self, ctx: &egui::Context) {
        match self.read_series() {
            Ok(experiment) => {
                self.launch(
                    ctx,
                    "paired warehouse experiment",
                    move |send| match run_series(experiment, |done, total| {
                        send(Message::Progress(done, total))
                    }) {
                        Ok(rows) => Message::Series(rows),
                        Err(error) => Message::Error(error),
                    },
                )
            }
            Err(error) => self.status(error, true),
        }
    }

    fn poll(&mut self) {
        while let Some(receiver) = self.receiver.as_ref() {
            match receiver.try_recv() {
                Ok(Message::Progress(done, total)) => {
                    self.progress = done as f32 / total as f32;
                    self.status(
                        format!("Наборов деталей рассчитано: {done} из {total}"),
                        false,
                    );
                }
                Ok(Message::Run(mut run, settings)) => {
                    self.queue_plot = vec![Line {
                        label: String::new(),
                        values: std::mem::take(&mut run.queue),
                    }];
                    self.status(
                        format!(
                            "Смена рассчитана · поступило {} деталей",
                            run.metrics.arrived
                        ),
                        false,
                    );
                    self.run = Some((run, settings));
                    self.focus = None;
                    self.moment = Moment::Arrival;
                    self.receiver = None;
                }
                Ok(Message::Series(rows)) => {
                    self.summary_plot = series_lines(&rows);
                    self.status(
                        format!("Серия завершена · {} строк результатов", rows.len()),
                        false,
                    );
                    self.summary = rows;
                    self.receiver = None;
                }
                Ok(Message::Error(error)) => {
                    self.status(error, true);
                    self.receiver = None;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.status("Расчёт завершился с ошибкой.", true);
                    self.receiver = None;
                }
            }
        }
    }

    fn sidebar(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("settings")
            .resizable(false)
            .exact_width(258.0)
            .frame(
                egui::Frame::new()
                    .fill(visuals::PANEL)
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.heading("Параметры поста");
                    ui.separator();
                    ui.add_enabled_ui(self.receiver.is_none(), |ui| {
                        edit(ui, "Смена, мин", &mut self.form.shift);
                        edit(ui, "Мест в очереди", &mut self.form.capacity);
                        edit(ui, "Средняя проверка, мин", &mut self.form.mean);
                        edit(ui, "Зерно генератора", &mut self.form.seed);
                        if self.page == Page::Run {
                            ui.add_space(6.0);
                            ui.separator();
                            ui.label(RichText::new("Один прогон").strong());
                            edit(ui, "Интенсивность, деталей/ч", &mut self.form.rate);
                            ui.label(RichText::new("Входной поток").color(MUTED));
                            pick(ui, "flow", &mut self.form.flow, Flow::ALL, Flow::label);
                            ui.label(RichText::new("Длительность проверки").color(MUTED));
                            pick(
                                ui,
                                "duration",
                                &mut self.form.duration,
                                Duration::ALL,
                                Duration::label,
                            );
                            ui.label(RichText::new("Очередь").color(MUTED));
                            pick(
                                ui,
                                "discipline",
                                &mut self.form.discipline,
                                Discipline::ALL,
                                Discipline::label,
                            );
                            ui.add_space(9.0);
                            if ui
                                .add_sized(
                                    [ui.available_width(), 34.0],
                                    primary("Запустить прогон"),
                                )
                                .clicked()
                            {
                                self.start_run(ctx);
                            }
                        }
                    });
                });
            });
    }

    fn run_page(&mut self, ui: &mut Ui) {
        let Some((run, settings)) = &self.run else {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.heading("Состояние поста");
                ui.label(RichText::new("Запустите прогон в панели справа.").color(MUTED));
            });
            return;
        };
        ui.label(
            RichText::new(format!(
                "{} · {} поток · {} мин · {} дет./ч",
                settings.discipline.label(),
                settings.flow.label().to_lowercase(),
                format_number(settings.shift),
                format_number(settings.rate)
            ))
            .color(MUTED),
        );
        let values = run.metrics.values();
        for (headings, values) in MEASURES.chunks(5).zip(values.chunks(5)) {
            ui.columns(5, |columns| {
                for ((column, heading), &value) in columns.iter_mut().zip(headings).zip(values) {
                    card().show(column, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(*heading).small().color(MUTED));
                        ui.label(
                            RichText::new(display(value))
                                .monospace()
                                .size(18.0)
                                .color(AMBER),
                        );
                    });
                }
            });
        }
        let mut selected_time = settings.shift;
        card().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.heading("Состояние поста");
                if ui
                    .selectable_label(self.focus.is_none(), "Конец смены")
                    .clicked()
                {
                    self.focus = None;
                }
                if let Some(index) = self.focus {
                    let record = &run.records[index];
                    ui.label(format!("Деталь №{}", record.part.id));
                    ui.selectable_value(&mut self.moment, Moment::Arrival, "Приход");
                    ui.add_enabled_ui(record.start.is_some(), |ui| {
                        ui.selectable_value(&mut self.moment, Moment::Start, "Начало");
                    });
                    ui.add_enabled_ui(record.finish.is_some(), |ui| {
                        ui.selectable_value(&mut self.moment, Moment::Finish, "Конец");
                    });
                    selected_time = match self.moment {
                        Moment::Arrival => record.part.arrival,
                        Moment::Start => record.start.unwrap_or(record.part.arrival),
                        Moment::Finish => record.finish.unwrap_or(record.part.arrival),
                    };
                }
                ui.label(
                    RichText::new(format!("t = {} мин", format_number(selected_time))).color(AMBER),
                );
            });
            draw_warehouse(ui, &run.at(selected_time), settings.discipline);
        });
        card().show(ui, |ui| {
            draw_chart(
                ui,
                &self.queue_plot,
                true,
                "Время смены, мин",
                "Деталей в очереди",
            )
        });
        ui.horizontal_wrapped(|ui| {
            ui.heading("Журнал деталей");
            ui.label(
                RichText::new("Нажмите номер детали, чтобы увидеть пост в момент события.")
                    .color(MUTED),
            );
        });
        let widths = [69.0, 82.0, 82.0, 92.0, 115.0];
        ui.horizontal(|ui| {
            for (heading, width) in [
                "Деталь",
                "Приход, мин",
                "Начало, мин",
                "Конец, мин",
                "Статус",
            ]
            .into_iter()
            .zip(widths)
            {
                ui.add_sized(
                    [width, 20.0],
                    egui::Label::new(RichText::new(heading).color(MUTED)).truncate(),
                );
            }
        });
        egui::ScrollArea::vertical()
            .id_salt("journal")
            .max_height(220.0)
            .show_rows(ui, 23.0, run.records.len(), |ui, range| {
                for index in range {
                    let record = &run.records[index];
                    ui.horizontal(|ui| {
                        let button = egui::Button::new(format!("#{}", record.part.id))
                            .selected(self.focus == Some(index));
                        if ui.add_sized([widths[0], 23.0], button).clicked() {
                            self.focus = Some(index);
                            self.moment = Moment::Arrival;
                        }
                        for (column, value) in [
                            format_number(record.part.arrival),
                            record.start.map_or_else(|| "—".into(), format_number),
                            record.finish.map_or_else(|| "—".into(), format_number),
                            record.status().into(),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            ui.add_sized(
                                [widths[column + 1], 23.0],
                                egui::Label::new(value).truncate(),
                            );
                        }
                    });
                }
            });
        if run.records.is_empty() {
            ui.label(RichText::new("За смену детали не поступили.").color(MUTED));
        }
    }

    fn series_page(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        card().show(ui, |ui| {
            ui.heading("Условия сравнения");
            ui.add_enabled_ui(self.receiver.is_none(), |ui| {
                ui.columns(3, |columns| {
                    columns[0].label(RichText::new("Интенсивности, дет./ч").color(MUTED));
                    columns[0].add(
                        egui::TextEdit::multiline(&mut self.rates)
                            .desired_rows(4)
                            .desired_width(115.0)
                            .hint_text("По одной на строку"),
                    );
                    columns[1].label(RichText::new("Входные потоки").color(MUTED));
                    for (&flow, selected) in Flow::ALL.iter().zip(self.flows.iter_mut()) {
                        columns[1].checkbox(selected, flow.label());
                    }
                    columns[2].label(RichText::new("Длительность").color(MUTED));
                    for (&duration, selected) in Duration::ALL.iter().zip(self.durations.iter_mut())
                    {
                        columns[2].checkbox(selected, duration.label());
                    }
                    edit(&mut columns[2], "Повторов", &mut self.repeats);
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.add(primary("Сравнить FIFO и FILO")).clicked() {
                        self.start_series(ctx);
                    }
                    if ui
                        .add_enabled(!self.summary.is_empty(), egui::Button::new("Экспорт CSV"))
                        .clicked()
                    {
                        self.save();
                    }
                });
            });
        });
        card().show(ui, |ui| {
            draw_chart(
                ui,
                &self.summary_plot,
                false,
                "Интенсивность, дет./ч",
                "Выпуск, дет./ч",
            )
        });
        if self.summary.is_empty() {
            return;
        }
        ui.heading("Результаты по повторам");
        egui::ScrollArea::both()
            .id_salt("summary")
            .max_height(340.0)
            .show(ui, |ui| {
                egui::Grid::new("summary table")
                    .striped(true)
                    .min_col_width(68.0)
                    .spacing([14.0, 6.0])
                    .show(ui, |ui| {
                        for heading in ["Дет./ч", "Поток", "Длительность", "Очередь", "Повторов"]
                            .into_iter()
                            .chain(MEASURES)
                            .chain(["Ст. откл. выпуска"])
                        {
                            ui.label(RichText::new(heading).color(AMBER));
                        }
                        ui.end_row();
                        for row in &self.summary {
                            let settings = row.settings;
                            ui.label(format_number(settings.rate));
                            ui.label(settings.flow.label());
                            ui.label(settings.duration.label());
                            ui.label(settings.discipline.label());
                            ui.label(row.repeats.to_string());
                            for value in row.averages.into_iter().chain([row.throughput_sd]) {
                                ui.label(display(value));
                            }
                            ui.end_row();
                        }
                    });
            });
    }

    fn save(&mut self) {
        let file = rfd::FileDialog::new()
            .set_title("Экспорт результатов")
            .set_file_name("sklad.csv")
            .add_filter("CSV", &["csv"])
            .save_file();
        if let Some(file) = file {
            match export_csv(&file, &self.summary) {
                Ok(()) => self.status(format!("CSV сохранён · {}", file.display()), false),
                Err(error) => self.status(format!("Не удалось сохранить CSV. {error}"), true),
            }
        }
    }
}

impl eframe::App for WarehouseApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll();
        egui::TopBottomPanel::top("header")
            .frame(
                egui::Frame::new()
                    .fill(visuals::PANEL)
                    .inner_margin(egui::Margin::symmetric(16, 9)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("ПОСТ КОНТРОЛЯ")
                            .color(AMBER)
                            .strong()
                            .size(22.0),
                    );
                    ui.separator();
                    ui.selectable_value(&mut self.page, Page::Run, "Смена");
                    ui.selectable_value(&mut self.page, Page::Series, "Сравнение FIFO и FILO");
                });
            });
        egui::TopBottomPanel::bottom("status")
            .frame(
                egui::Frame::new()
                    .fill(visuals::PANEL)
                    .inner_margin(egui::Margin::symmetric(14, 5)),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if self.receiver.is_some() {
                        ui.add(egui::ProgressBar::new(self.progress).desired_width(132.0));
                    }
                    ui.label(RichText::new(&self.status).color(if self.error {
                        Color32::from_rgb(255, 145, 137)
                    } else {
                        MUTED
                    }));
                });
            });
        self.sidebar(ctx);
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .id_salt(match self.page {
                    Page::Run => "run_page",
                    Page::Series => "series_page",
                })
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    match self.page {
                        Page::Run => self.run_page(ui),
                        Page::Series => self.series_page(ui, ctx),
                    }
                });
        });
    }
}

fn parse_number(raw: &str, label: &str) -> Result<f64, String> {
    raw.trim()
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
        .ok_or_else(|| format!("Введите конечное число в поле «{label}»."))
}

fn parse_integer<T: std::str::FromStr>(raw: &str, label: &str) -> Result<T, String> {
    raw.trim()
        .parse()
        .map_err(|_| format!("Введите целое число от нуля в поле «{label}»."))
}

fn edit(ui: &mut Ui, caption: &str, text: &mut String) {
    ui.label(RichText::new(caption).color(MUTED));
    ui.add(egui::TextEdit::singleline(text).desired_width(132.0));
}

fn pick<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: &'static str,
    selected: &mut T,
    options: &[T],
    label: fn(T) -> &'static str,
) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(label(*selected))
        .width(177.0)
        .show_ui(ui, |ui| {
            for &option in options {
                ui.selectable_value(selected, option, label(option));
            }
        });
}

fn series_lines(rows: &[Summary]) -> Vec<Line> {
    let mut lines = Vec::new();
    for &flow in Flow::ALL {
        for &duration in Duration::ALL {
            for &rule in Discipline::ALL {
                let values: Vec<_> = rows
                    .iter()
                    .filter(|row| {
                        let settings = row.settings;
                        settings.flow == flow
                            && settings.duration == duration
                            && settings.discipline == rule
                    })
                    .filter_map(|row| row.averages[0].map(|value| (row.settings.rate, value)))
                    .collect();
                if !values.is_empty() {
                    let flow = if flow == Flow::Regular {
                        "Рег."
                    } else {
                        "Пуассон"
                    };
                    let duration = if duration == Duration::Fixed {
                        "пост."
                    } else {
                        "эксп."
                    };
                    lines.push(Line {
                        label: format!("{flow} · {duration} · {}", rule.label()),
                        values,
                    });
                }
            }
        }
    }
    lines
}

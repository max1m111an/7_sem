use crate::{
    experiment::{export_csv, export_events, run_series, Experiment, Summary},
    model::{
        generate, intensity_steps, simulate, Channel, Discipline, Duration, Flow, Run, Settings,
        MAX_CHANNELS, MEASURES,
    },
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
    Flows,
    Series,
}

#[derive(Clone, Copy, PartialEq)]
enum Moment {
    Arrival,
    Start,
    Finish,
}

#[derive(Clone, Copy, PartialEq)]
enum FlowView {
    Total,
    ChannelOutput(usize),
    ChannelTimes(usize),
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
    bucket: String,
    seed: String,
    flow: Flow,
    duration: Duration,
    discipline: Discipline,
    posts: Vec<PostForm>,
}

struct PostForm {
    multiplier: String,
    mode: Option<Duration>,
}

impl Form {
    fn read(&self, rate: f64) -> Result<Settings, String> {
        let mut channels = [Channel::DEFAULT; MAX_CHANNELS];
        for (index, (channel, form)) in channels.iter_mut().zip(&self.posts).enumerate() {
            *channel = Channel {
                multiplier: parse_number(
                    &form.multiplier,
                    &format!("Множитель поста №{}", index + 1),
                )?,
                mode: form.mode,
            };
        }
        let settings = Settings {
            rate,
            shift: parse_number(&self.shift, "Смена")?,
            capacity: parse_integer(&self.capacity, "Мест в очереди")?,
            mean: parse_number(&self.mean, "Среднее время проверки")?,
            bucket: parse_number(&self.bucket, "Шаг графика")?,
            seed: parse_integer(&self.seed, "Зерно")?,
            flow: self.flow,
            duration: self.duration,
            discipline: self.discipline,
            channel_count: self.posts.len(),
            channels,
        };
        settings.validate()?;
        Ok(settings)
    }
}

impl Default for Form {
    fn default() -> Self {
        let base = Settings::default();
        Self {
            rate: "22".into(),
            shift: format_number(base.shift),
            capacity: base.capacity.to_string(),
            mean: format_number(base.mean),
            bucket: format_number(base.bucket),
            seed: base.seed.to_string(),
            flow: base.flow,
            duration: base.duration,
            discipline: base.discipline,
            posts: vec![
                PostForm {
                    multiplier: "1".into(),
                    mode: None,
                },
                PostForm {
                    multiplier: "1,3".into(),
                    mode: None,
                },
            ],
        }
    }
}

pub struct WarehouseApp {
    page: Page,
    form: Form,
    run: Option<(Run, Settings)>,
    queue_plot: Vec<Line>,
    flow_plot: Vec<Line>,
    flow_view: FlowView,
    summary: Vec<Summary>,
    summary_plot: Vec<Line>,
    focus: Option<usize>,
    moment: Moment,
    rates: String,
    repeats: String,
    flows: [bool; Flow::ALL.len()],
    durations: [bool; Duration::ALL.len()],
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
            flow_plot: Vec::new(),
            flow_view: FlowView::Total,
            summary: Vec::new(),
            summary_plot: Vec::new(),
            focus: None,
            moment: Moment::Arrival,
            rates: "6\n12\n18\n24\n30\n36\n42".into(),
            repeats: "20".into(),
            flows: [true, true, false],
            durations: [true, true, false],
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
                    self.flow_view = FlowView::Total;
                    self.flow_plot = flow_lines(&run, settings, self.flow_view);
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
                    ui.heading("Параметры склада");
                    ui.separator();
                    ui.add_enabled_ui(self.receiver.is_none(), |ui| {
                        edit(ui, "Смена, мин", &mut self.form.shift);
                        edit(ui, "Мест в очереди", &mut self.form.capacity);
                        edit(ui, "Средняя проверка, мин", &mut self.form.mean);
                        edit(ui, "Зерно генератора", &mut self.form.seed);
                        edit(ui, "Шаг графика, мин", &mut self.form.bucket);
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
                        self.post_settings(ui);
                    });
                });
            });
    }

    fn post_settings(&mut self, ui: &mut Ui) {
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Постов").strong());
            let mut count = self.form.posts.len();
            if ui
                .add(egui::DragValue::new(&mut count).range(1..=MAX_CHANNELS))
                .changed()
            {
                self.form.posts.resize_with(count, || PostForm {
                    multiplier: "1".into(),
                    mode: None,
                });
            }
        });
        for (index, post) in self.form.posts.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                ui.horizontal(|ui| {
                    ui.label(format!("№{}", index + 1));
                    ui.add(egui::TextEdit::singleline(&mut post.multiplier).desired_width(40.0))
                        .on_hover_text("Множитель базового времени проверки");
                    egui::ComboBox::from_id_salt("post-mode")
                        .selected_text(post.mode.map_or("Общий", Duration::label))
                        .width(112.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut post.mode, None, "Общий");
                            for &mode in Duration::ALL {
                                ui.selectable_value(&mut post.mode, Some(mode), mode.label());
                            }
                        });
                });
            });
        }
    }

    fn run_page(&mut self, ui: &mut Ui) {
        let Some((run, settings)) = &self.run else {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.heading("Состояние постов");
                ui.label(RichText::new("Запустите прогон в панели справа.").color(MUTED));
            });
            return;
        };
        ui.label(
            RichText::new(format!(
                "{} · {} · {} мин · {} дет./ч · постов {}",
                settings.discipline.label(),
                settings.flow.label().to_lowercase(),
                format_number(settings.shift),
                format_number(settings.rate),
                settings.channel_count,
            ))
            .color(MUTED),
        );
        let values = run.metrics.values();
        for (headings, values) in MEASURES[..10].chunks(5).zip(values.chunks(5)) {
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
                ui.heading("Состояние постов");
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
                RichText::new("Нажмите номер детали, чтобы увидеть посты в момент события.")
                    .color(MUTED),
            );
        });
        let widths = [58.0, 73.0, 73.0, 73.0, 51.0, 75.0, 78.0];
        ui.horizontal(|ui| {
            for (heading, width) in [
                "Деталь",
                "Приход, мин",
                "Начало, мин",
                "Конец, мин",
                "Пост",
                "Время, мин",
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
                            record
                                .channel
                                .map_or_else(|| "—".into(), |post| post.to_string()),
                            record.service.map_or_else(|| "—".into(), format_number),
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

    fn flows_page(&mut self, ui: &mut Ui) {
        let Some((run, settings)) = &self.run else {
            ui.label("Запустите смену, чтобы увидеть статистику потоков.");
            return;
        };
        ui.heading("Входной и выходной потоки");
        ui.label(
            RichText::new(format!(
                "Окно графика — {} мин · {}",
                format_number(settings.bucket),
                settings.discipline.label()
            ))
            .color(MUTED),
        );
        let previous = self.flow_view;
        let caption = match self.flow_view {
            FlowView::Total => "Вход и общий выход".into(),
            FlowView::ChannelOutput(post) => format!("Интенсивность выхода поста №{post}"),
            FlowView::ChannelTimes(post) => format!("Длительность проверок поста №{post}"),
        };
        let mut save_events = false;
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("flow view")
                .selected_text(caption)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.flow_view, FlowView::Total, "Вход и общий выход");
                    for post in 1..=settings.channel_count {
                        ui.selectable_value(
                            &mut self.flow_view,
                            FlowView::ChannelOutput(post),
                            format!("Интенсивность выхода поста №{post}"),
                        );
                        ui.selectable_value(
                            &mut self.flow_view,
                            FlowView::ChannelTimes(post),
                            format!("Длительность проверок поста №{post}"),
                        );
                    }
                });
            save_events = ui.button("CSV журнала").clicked();
        });
        if previous != self.flow_view {
            self.flow_plot = flow_lines(run, *settings, self.flow_view);
        }
        let duration = matches!(self.flow_view, FlowView::ChannelTimes(_));
        card().show(ui, |ui| {
            draw_chart(
                ui,
                &self.flow_plot,
                !duration,
                "Время смены, мин",
                if duration {
                    "Длительность проверки, мин"
                } else {
                    "Интенсивность, дет./ч"
                },
            )
        });
        egui::Grid::new("flow stats")
            .striped(true)
            .spacing([16.0, 8.0])
            .show(ui, |ui| {
                heading_row(
                    ui,
                    [
                        "Поток",
                        "Событий",
                        "Дет./ч",
                        "Интервал, мин",
                        "σ, мин",
                        "CV",
                    ],
                );
                for (label, events, rate, stats) in [
                    (
                        "Вход",
                        run.metrics.arrived,
                        run.metrics.input_rate,
                        run.metrics.input_stats,
                    ),
                    (
                        "Выход",
                        run.metrics.completed,
                        run.metrics.throughput,
                        run.metrics.output_stats,
                    ),
                ] {
                    ui.label(label);
                    ui.label(events.to_string());
                    for value in [Some(rate), stats.mean, stats.sd, stats.cv] {
                        ui.label(display(value));
                    }
                    ui.end_row();
                }
            });
        ui.heading("Поток обслуживания по постам");
        egui::ScrollArea::horizontal()
            .id_salt("channel stats")
            .show(ui, |ui| {
                egui::Grid::new("post stats")
                    .striped(true)
                    .spacing([13.0, 8.0])
                    .show(ui, |ui| {
                        heading_row(
                            ui,
                            [
                                "Пост",
                                "Режим",
                                "Начато",
                                "Выход",
                                "Дет./ч",
                                "Загрузка, %",
                                "Проверка, мин",
                                "σ проверки",
                                "CV проверки",
                                "Интервал выхода, мин",
                                "CV выхода",
                            ],
                        );
                        for (index, (post, stats)) in
                            settings.posts().iter().zip(&run.channels).enumerate()
                        {
                            ui.label((index + 1).to_string());
                            ui.label(post.mode.unwrap_or(settings.duration).label());
                            ui.label(stats.started.to_string());
                            ui.label(stats.completed.to_string());
                            for value in [
                                Some(stats.throughput),
                                Some(stats.utilization * 100.0),
                                stats.service.mean,
                                stats.service.sd,
                                stats.service.cv,
                                stats.output.mean,
                                stats.output.cv,
                            ] {
                                ui.label(display(value));
                            }
                            ui.end_row();
                        }
                    });
            });
        if save_events {
            let file = rfd::FileDialog::new()
                .set_title("Экспорт журнала")
                .set_file_name("sklad-events.csv")
                .add_filter("CSV", &["csv"])
                .save_file();
            if let Some(file) = file {
                match export_events(&file, run) {
                    Ok(()) => self.status(format!("CSV сохранён · {}", file.display()), false),
                    Err(error) => self.status(format!("Не удалось сохранить CSV. {error}"), true),
                }
            }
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
                            .chain(["Ст. откл. выпуска", "Выпуск по постам, дет./ч"])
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
                            let rates: Vec<_> = row
                                .channels
                                .iter()
                                .enumerate()
                                .map(|(index, values)| {
                                    format!("{}: {}", index + 1, display(values[0]))
                                })
                                .collect();
                            ui.label(rates.join("  |  "));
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
                        RichText::new("СКЛАДСКОЙ КОНТРОЛЬ")
                            .color(AMBER)
                            .strong()
                            .size(22.0),
                    );
                    ui.separator();
                    ui.selectable_value(&mut self.page, Page::Run, "Смена");
                    ui.selectable_value(&mut self.page, Page::Flows, "Потоки и посты");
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
                    Page::Flows => "flows_page",
                    Page::Series => "series_page",
                })
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    match self.page {
                        Page::Run => self.run_page(ui),
                        Page::Flows => self.flows_page(ui),
                        Page::Series => self.series_page(ui, ctx),
                    }
                });
        });
    }
}

fn heading_row<const N: usize>(ui: &mut Ui, headings: [&str; N]) {
    for heading in headings {
        ui.label(RichText::new(heading).color(AMBER));
    }
    ui.end_row();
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
                    let flow = match flow {
                        Flow::Regular => "Рег.",
                        Flow::Poisson => "Пуассон",
                        Flow::Erlang => "Эрланг",
                    };
                    let duration = match duration {
                        Duration::Fixed => "пост.",
                        Duration::Exponential => "эксп.",
                        Duration::Uniform => "равн.",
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

fn flow_lines(run: &Run, settings: Settings, view: FlowView) -> Vec<Line> {
    if let FlowView::ChannelTimes(post) = view {
        let mut values: Vec<_> = run
            .records
            .iter()
            .filter(|record| record.channel == Some(post))
            .filter_map(|record| record.start.zip(record.service))
            .collect();
        values.sort_by(|left, right| left.0.total_cmp(&right.0));
        return if values.is_empty() {
            Vec::new()
        } else {
            vec![Line {
                label: format!("Пост №{post}"),
                values,
            }]
        };
    }
    let mut lines = vec![
        Line {
            label: "Вход".into(),
            values: intensity_steps(
                run.records.iter().map(|record| record.part.arrival),
                settings.shift,
                settings.bucket,
            ),
        },
        Line {
            label: "Общий выход".into(),
            values: intensity_steps(
                run.departures.iter().copied(),
                settings.shift,
                settings.bucket,
            ),
        },
    ];
    if let FlowView::ChannelOutput(post) = view {
        let times = run
            .records
            .iter()
            .filter(|record| record.channel == Some(post))
            .filter_map(|record| record.finish);
        lines.push(Line {
            label: format!("Выход поста №{post}"),
            values: intensity_steps(times, settings.shift, settings.bucket),
        });
    }
    lines
}

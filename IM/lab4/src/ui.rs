use crate::{
    model::{
        generate, intensity_steps, simulate, Channel, Discipline, Duration, Flow, Run, Settings,
        MAX_CHANNELS,
    },
    visuals::{self, card, display, draw_chart, format_number, primary, Line, AMBER, MUTED},
};
use eframe::egui::{self, Color32, RichText, Ui};
use std::{
    ops::RangeInclusive,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Run,
    Flows,
}

#[derive(Clone, Copy, PartialEq)]
enum FlowView {
    Total,
    ChannelOutput(usize),
    ChannelTimes(usize),
}

enum Message {
    Run(Run, Settings),
    Error(String),
}

struct Form {
    rate: f64,
    shift: f64,
    capacity: usize,
    mean: f64,
    bucket: f64,
    seed: u64,
    flow: Flow,
    duration: Duration,
    discipline: Discipline,
    posts: Vec<PostForm>,
}

struct PostForm {
    multiplier: f64,
    mode: Option<Duration>,
}

impl Form {
    fn settings(&self) -> Settings {
        let mut channels = [Channel::DEFAULT; MAX_CHANNELS];
        for (channel, post) in channels.iter_mut().zip(&self.posts) {
            *channel = Channel {
                multiplier: post.multiplier,
                mode: post.mode,
            };
        }
        Settings {
            rate: self.rate,
            shift: self.shift,
            capacity: self.capacity,
            mean: self.mean,
            bucket: self.bucket,
            seed: self.seed,
            flow: self.flow,
            duration: self.duration,
            discipline: self.discipline,
            channel_count: self.posts.len(),
            channels,
        }
    }
}

impl Default for Form {
    fn default() -> Self {
        let base = Settings::default();
        Self {
            rate: base.rate,
            shift: base.shift,
            capacity: base.capacity,
            mean: base.mean,
            bucket: base.bucket,
            seed: base.seed,
            flow: base.flow,
            duration: base.duration,
            discipline: base.discipline,
            posts: vec![
                PostForm {
                    multiplier: 1.0,
                    mode: None,
                },
                PostForm {
                    multiplier: 1.3,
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
    receiver: Option<Receiver<Message>>,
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
            receiver: None,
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
        work: impl FnOnce() -> Message + Send + 'static,
    ) {
        let ctx = context.clone();
        let (sender, receiver) = mpsc::channel();
        let result = thread::Builder::new().name(name.into()).spawn(move || {
            let _ = sender.send(work());
            ctx.request_repaint();
        });
        match result {
            Ok(_) => {
                self.receiver = Some(receiver);
                self.status("Выполняется расчёт…", false);
            }
            Err(error) => self.status(format!("Не удалось запустить расчёт. {error}"), true),
        }
    }

    fn start_run(&mut self, ctx: &egui::Context) {
        let settings = self.form.settings();
        if let Err(error) = settings.validate() {
            self.status(error, true);
            return;
        }
        self.launch(ctx, "one simulated shift", move || {
            match generate(settings) {
                Ok(parts) => Message::Run(simulate(&parts, settings, true), settings),
                Err(error) => Message::Error(error),
            }
        });
    }

    fn poll(&mut self) {
        while let Some(receiver) = self.receiver.as_ref() {
            match receiver.try_recv() {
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
            .exact_width(298.0)
            .frame(
                egui::Frame::new()
                    .fill(visuals::PANEL)
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.heading("Параметры системы");
                    ui.label(
                        RichText::new(
                            "Многоканальная СМО с очередью: до 12 постов и общая очередь.",
                        )
                        .small()
                        .color(MUTED),
                    );
                    ui.separator();
                    ui.add_enabled_ui(self.receiver.is_none(), |ui| {
                        ui.label(RichText::new("Условия эксперимента").strong());
                        slider_f64(
                            ui,
                            "Длительность смены",
                            &mut self.form.shift,
                            30.0..=1440.0,
                            " мин",
                            0,
                        );
                        slider_u64(ui, "Зерно генератора", &mut self.form.seed, 0..=9999);
                        slider_f64(
                            ui,
                            "Шаг графика",
                            &mut self.form.bucket,
                            1.0..=120.0,
                            " мин",
                            0,
                        );

                        ui.add_space(6.0);
                        ui.separator();
                        ui.label(RichText::new("Входной поток").strong());
                        slider_f64(
                            ui,
                            "Интенсивность λ",
                            &mut self.form.rate,
                            0.0..=60.0,
                            " дет./ч",
                            1,
                        );
                        ui.label(RichText::new("Статистика входного потока").color(MUTED));
                        pick(ui, "flow", &mut self.form.flow, Flow::ALL, Flow::label);

                        ui.add_space(6.0);
                        ui.separator();
                        ui.label(RichText::new("Поток обслуживания").strong());
                        slider_f64(
                            ui,
                            "Среднее время обслуживания",
                            &mut self.form.mean,
                            0.5..=30.0,
                            " мин",
                            1,
                        );
                        let settings = self.form.settings();
                        ui.label(
                            RichText::new(format!(
                                "Интенсивность обслуживания μ = {} дет./ч",
                                format_number(settings.service_rate())
                            ))
                            .small()
                            .color(MUTED),
                        );
                        ui.label(RichText::new("Распределение длительности").color(MUTED));
                        pick(
                            ui,
                            "duration",
                            &mut self.form.duration,
                            Duration::ALL,
                            Duration::label,
                        );
                        ui.label(RichText::new("Число каналов обслуживания n").color(MUTED));
                        let mut channels = self.form.posts.len();
                        if ui
                            .add(egui::Slider::new(&mut channels, 1..=MAX_CHANNELS))
                            .changed()
                        {
                            self.form.posts.resize_with(channels, PostForm::default);
                        }
                        ui.add_space(2.0);

                        ui.add_space(6.0);
                        ui.separator();
                        ui.label(RichText::new("Очередь").strong());
                        slider_usize(ui, "Вместимость очереди", &mut self.form.capacity, 0..=50);
                        ui.label(RichText::new("Порядок обслуживания очереди").color(MUTED));
                        pick(
                            ui,
                            "discipline",
                            &mut self.form.discipline,
                            Discipline::ALL,
                            Discipline::label,
                        );
                        ui.label(
                            RichText::new(format!(
                                "Загрузка ρ = λ/(nμ) = {}",
                                format_number(self.form.settings().load())
                            ))
                            .small()
                            .color(MUTED),
                        );

                        egui::CollapsingHeader::new("Настройка постов")
                            .default_open(false)
                            .show(ui, |ui| {
                                for (index, post) in self.form.posts.iter_mut().enumerate() {
                                    ui.push_id(index, |ui| {
                                        slider_f64(
                                            ui,
                                            &format!("Пост №{} · множитель", index + 1),
                                            &mut post.multiplier,
                                            0.5..=3.0,
                                            "×",
                                            2,
                                        );
                                        egui::ComboBox::from_id_salt("post-mode")
                                            .selected_text(
                                                post.mode.map_or("Общий", Duration::label),
                                            )
                                            .width(177.0)
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(&mut post.mode, None, "Общий");
                                                for &mode in Duration::ALL {
                                                    ui.selectable_value(
                                                        &mut post.mode,
                                                        Some(mode),
                                                        mode.label(),
                                                    );
                                                }
                                            });
                                        ui.add_space(3.0);
                                    });
                                }
                            });

                        ui.add_space(9.0);
                        if ui
                            .add_sized([ui.available_width(), 34.0], primary("Запустить прогон"))
                            .clicked()
                        {
                            self.start_run(ctx);
                        }
                    });
                });
            });
    }

    fn run_page(&mut self, ui: &mut Ui) {
        let Some((run, settings)) = &self.run else {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.heading("Смена ещё не рассчитана");
                ui.label(
                    RichText::new("Настройте параметры справа и нажмите «Запустить прогон».")
                        .color(MUTED),
                );
            });
            return;
        };
        let service_rate = settings.service_rate();
        let load = settings.load();
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.heading("Многоканальная СМО с очередью");
            ui.label(
                RichText::new(
                    "Пропускная способность зависит от интенсивности и статистики входного потока, потока обслуживания, числа каналов и порядка обслуживания очереди.",
                )
                .color(MUTED),
            );
            egui::Grid::new("model_summary")
                .num_columns(2)
                .striped(true)
                .spacing([18.0, 5.0])
                .show(ui, |ui| {
                    summary_row(
                        ui,
                        "Число каналов обслуживания n",
                        settings.channel_count.to_string(),
                    );
                    summary_row(
                        ui,
                        "Интенсивность входного потока λ",
                        format!("{} дет./ч", format_number(settings.rate)),
                    );
                    summary_row(ui, "Статистика входного потока", settings.flow.label());
                    summary_row(
                        ui,
                        "Поток обслуживания",
                        format!(
                            "{}, среднее {} мин",
                            settings.duration.label().to_lowercase(),
                            format_number(settings.mean)
                        ),
                    );
                    summary_row(
                        ui,
                        "Интенсивность обслуживания μ",
                        format!("{} дет./ч в среднем", format_number(service_rate)),
                    );
                    summary_row(
                        ui,
                        "Порядок обслуживания очереди",
                        settings.discipline.label(),
                    );
                    summary_row(
                        ui,
                        "Вместимость очереди",
                        format!("{} мест", settings.capacity),
                    );
                    summary_row(ui, "Загрузка ρ = λ/(nμ)", format_number(load));
                    summary_row(
                        ui,
                        "Длительность смены",
                        format!("{} мин", format_number(settings.shift)),
                    );
                });
        });

        let metrics = &run.metrics;
        let refusal = metrics.refusal.map(|value| value * 100.0);
        let utilization = metrics.utilization * 100.0;

        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("Пропускная способность системы")
                    .small()
                    .color(MUTED),
            );
            ui.label(
                RichText::new(format!("{} дет./ч", format_number(metrics.throughput)))
                    .monospace()
                    .size(28.0)
                    .color(AMBER),
            );
            ui.label(
                RichText::new(
                    "Фактический выпуск за смену при заданных входном потоке, потоке обслуживания, числе каналов и порядке очереди.",
                )
                .small()
                .color(MUTED),
            );
        });

        ui.add_space(4.0);
        ui.heading("Итоги смены");
        ui.label(
            RichText::new("Сколько деталей прошло через посты и что с ними произошло.")
                .color(MUTED),
        );
        ui.columns(4, |columns| {
            stat_card(
                &mut columns[0],
                "Поступило",
                metrics.arrived.to_string(),
                "деталей пришло на контроль",
            );
            stat_card(
                &mut columns[1],
                "Проверено",
                metrics.completed.to_string(),
                "деталей прошли контроль",
            );
            stat_card(
                &mut columns[2],
                "Отказов",
                metrics.rejected.to_string(),
                "не поместились в очередь",
            );
            stat_card(
                &mut columns[3],
                "Осталось",
                metrics.remaining.to_string(),
                "ждут проверки к концу смены",
            );
        });

        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(format!(
                    "Баланс: поступило {} = проверено {} + отказы {} + осталось {}",
                    metrics.arrived, metrics.completed, metrics.rejected, metrics.remaining
                ))
                .color(MUTED),
            );
            if metrics.arrived > 0 {
                ui.add(
                    egui::ProgressBar::new(metrics.completed as f32 / metrics.arrived as f32).text(
                        format!(
                            "Проверено {} из {} деталей",
                            metrics.completed, metrics.arrived
                        ),
                    ),
                );
            }
        });

        ui.add_space(6.0);
        ui.heading("Очередь и ожидание");
        ui.label(
            RichText::new("Как общая очередь и загрузка постов влияют на ожидание.").color(MUTED),
        );
        ui.columns(3, |columns| {
            stat_card(
                &mut columns[0],
                "Доля отказов, %",
                display(refusal),
                "доля отказов среди поступивших",
            );
            stat_card(
                &mut columns[1],
                "Среднее ожидание, мин",
                display(metrics.wait),
                "от прихода до начала проверки",
            );
            stat_card(
                &mut columns[2],
                "P95 ожидания, мин",
                display(metrics.wait_p95),
                "95% деталей ждали не дольше",
            );
        });
        ui.columns(2, |columns| {
            stat_card(
                &mut columns[0],
                "Пик очереди, деталей",
                metrics.max_queue.to_string(),
                "максимум одновременно в очереди",
            );
            stat_card(
                &mut columns[1],
                "Средняя загрузка постов, %",
                display(Some(utilization)),
                "доля времени смены, когда посты заняты",
            );
        });

        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.heading("Очередь в течение смены");
            ui.label(
                RichText::new("Ступень показывает, сколько деталей ждут проверки в этот момент.")
                    .color(MUTED),
            );
            draw_chart(
                ui,
                &self.queue_plot,
                true,
                "Время смены, мин",
                "Деталей в очереди",
            );
        });

        ui.horizontal_wrapped(|ui| {
            ui.heading("Журнал деталей");
            ui.label(
                RichText::new(
                    "Для каждой детали: время прихода, ожидания, начала и конца проверки.",
                )
                .color(MUTED),
            );
        });
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            let widths = [58.0, 72.0, 78.0, 72.0, 72.0, 50.0, 68.0, 88.0];
            ui.horizontal(|ui| {
                for (heading, width) in [
                    "Деталь",
                    "Приход, мин",
                    "Ожидание, мин",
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
                .max_height(240.0)
                .show_rows(ui, 23.0, run.records.len(), |ui, range| {
                    for index in range {
                        let record = &run.records[index];
                        let wait = record.start.map(|start| start - record.part.arrival);
                        ui.horizontal(|ui| {
                            ui.add_sized(
                                [widths[0], 23.0],
                                egui::Label::new(format!("#{}", record.part.id)),
                            );
                            for (column, value) in [
                                format_number(record.part.arrival),
                                wait.map_or_else(|| "—".into(), format_number),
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
        });
    }

    fn flows_page(&mut self, ui: &mut Ui) {
        let Some((run, settings)) = &self.run else {
            ui.label("Запустите смену, чтобы увидеть статистику потоков.");
            return;
        };
        ui.heading("Входной и выходной потоки");
        ui.label(
            RichText::new(format!(
                "Окно графика — {} мин · {} · {} каналов",
                format_number(settings.bucket),
                settings.discipline.label(),
                settings.channel_count
            ))
            .color(MUTED),
        );
        let previous = self.flow_view;
        let caption = match self.flow_view {
            FlowView::Total => "Вход и общий выход".into(),
            FlowView::ChannelOutput(post) => format!("Интенсивность выхода поста №{post}"),
            FlowView::ChannelTimes(post) => format!("Длительность проверок поста №{post}"),
        };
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
                    ui.label(RichText::new("Многоканальная СМО с очередью").color(MUTED));
                    ui.separator();
                    ui.selectable_value(&mut self.page, Page::Run, "Смена");
                    ui.selectable_value(&mut self.page, Page::Flows, "Потоки и посты");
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
                        ui.spinner();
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
                })
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    match self.page {
                        Page::Run => self.run_page(ui),
                        Page::Flows => self.flows_page(ui),
                    }
                });
        });
    }
}

impl Default for PostForm {
    fn default() -> Self {
        Self {
            multiplier: 1.0,
            mode: None,
        }
    }
}

fn summary_row(ui: &mut Ui, label: &str, value: impl Into<String>) {
    ui.label(RichText::new(label).color(MUTED));
    ui.label(RichText::new(value).strong());
    ui.end_row();
}

fn stat_card(ui: &mut Ui, title: &str, value: String, hint: &str) {
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height(72.0);
        ui.label(RichText::new(title).small().color(MUTED));
        ui.label(RichText::new(value).monospace().size(20.0).color(AMBER));
        ui.label(RichText::new(hint).small().color(MUTED));
    });
}

fn slider_f64(
    ui: &mut Ui,
    caption: &str,
    value: &mut f64,
    range: RangeInclusive<f64>,
    suffix: &str,
    decimals: usize,
) {
    ui.label(RichText::new(caption).color(MUTED));
    ui.add(
        egui::Slider::new(value, range)
            .suffix(suffix)
            .fixed_decimals(decimals),
    );
    ui.add_space(2.0);
}

fn slider_usize(ui: &mut Ui, caption: &str, value: &mut usize, range: RangeInclusive<usize>) {
    ui.label(RichText::new(caption).color(MUTED));
    ui.add(egui::Slider::new(value, range));
    ui.add_space(2.0);
}

fn slider_u64(ui: &mut Ui, caption: &str, value: &mut u64, range: RangeInclusive<u64>) {
    ui.label(RichText::new(caption).color(MUTED));
    ui.add(egui::Slider::new(value, range));
    ui.add_space(2.0);
}

fn heading_row<const N: usize>(ui: &mut Ui, headings: [&str; N]) {
    for heading in headings {
        ui.label(RichText::new(heading).color(AMBER));
    }
    ui.end_row();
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

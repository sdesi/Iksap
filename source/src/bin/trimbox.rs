use std::{env, process::ExitCode};

fn main() -> ExitCode {
    let status = run();
    #[cfg(windows)]
    {
        use std::io::{self, IsTerminal};
        unsafe extern "system" {
            fn GetConsoleProcessList(ids: *mut u32, capacity: u32) -> u32;
        }
        // Keep Explorer's new console open, but never pause scripts or an existing shell.
        let mut id = 0;
        if io::stdin().is_terminal()
            && io::stdout().is_terminal()
            && unsafe { GetConsoleProcessList(&mut id, 1) } == 1
        {
            println!("\nНажми Enter, чтобы закрыть окно.");
            let _ = io::stdin().read_line(&mut String::new());
        }
    }
    status
}

fn run() -> ExitCode {
    let paths = env::args_os().skip(1);
    if paths.len() == 0 {
        eprintln!(
            "TrimBox  ·  Перетащи один или несколько PDF на значок программы.\nКоманда для терминала — trimbox файл.pdf [ещё.pdf …]"
        );
        return ExitCode::from(2);
    }
    let mut status = ExitCode::SUCCESS;
    for path in paths {
        println!("\n{}", path.to_string_lossy());
        let report = match trimbox::inspect(&path) {
            Ok(report) => report,
            Err(e) => {
                println!("  Ошибка чтения — {e}");
                status = ExitCode::FAILURE;
                continue;
            }
        };
        let profiles = report.profiles.join(", ");
        println!("  Output Intent — {}", if profiles.is_empty() { "не указан" } else { &profiles });
        for (i, page) in report.pages.iter().enumerate() {
            let [w, h] = page.size_mm;
            let bleed = match page.bleed_mm {
                Some([l, t, r, b]) => format!("{l:.2}/{t:.2}/{r:.2}/{b:.2} мм"),
                None => "неизвестны".into(),
            };
            print!(
                "  Стр. {}  {w:.2} × {h:.2} мм ({})  ·  Вылеты (Л/В/П/Н) {bleed}",
                i + 1,
                page.size_source
            );
            match &page.artwork {
                Ok(art) => {
                    let images = match art.ppi {
                        Some((min, max)) if min.round() == max.round() => format!("{min:.0} PPI"),
                        Some((min, max)) => format!("{min:.0}–{max:.0} PPI"),
                        None => "растр не найден".into(),
                    };
                    let text = if art.live_text { "есть" } else { "не найден" };
                    println!("  ·  {images}  ·  Живой текст {text}");
                }
                Err(e) => {
                    println!("  ·  Не удалось проверить растр и текст — {e}");
                    status = ExitCode::FAILURE;
                }
            }
        }
    }
    status
}

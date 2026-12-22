<div align="center">
  <img src="docs/app-icon.png" width="132" alt="DynamicIsland">
  <h1>DynamicIsland</h1>
  <p><strong>Живой слой Windows для музыки, заметок и ежедневных инструментов.</strong></p>
  <p>Капсула и чёлка раскрываются поверх работы, когда нужны, и спокойно исчезают в остальное время.</p>
  <p>
    <a href="https://github.com/FSDITM/DynamicIsland/releases/latest"><img src="https://img.shields.io/github/v/release/FSDITM/DynamicIsland?style=flat-square&logo=github&label=release" alt="Latest release"></a>
    <a href="https://github.com/FSDITM/DynamicIsland/releases/latest"><img src="https://img.shields.io/github/downloads/FSDITM/DynamicIsland/total?style=flat-square&logo=windows&label=downloads" alt="Downloads"></a>
    <a href="LICENSE"><img src="https://img.shields.io/github/license/FSDITM/DynamicIsland?style=flat-square&label=MIT" alt="MIT license"></a>
    <a href="https://github.com/FSDITM/DynamicIsland/actions/workflows/release.yml"><img src="https://img.shields.io/github/actions/workflow/status/FSDITM/DynamicIsland/release.yml?style=flat-square&logo=github-actions&label=build" alt="Build status"></a>
  </p>
  <p><a href="https://github.com/FSDITM/DynamicIsland/releases/latest"><strong>Скачать 3.0.0</strong></a> · <a href="#две-формы">Две формы</a> · <a href="#галерея">Галерея</a> · <a href="#сборка">Сборка</a></p>
</div>

<p align="center">
  <img src="docs/island.gif" width="86%" alt="Анимация раскрытия DynamicIsland с плеером">
</p>

## Что это

DynamicIsland — нативный оверлей для Windows на Rust, Direct3D 12 и DirectComposition. Он живёт у края экрана, показывает нужное состояние одним взглядом и не превращается в ещё одно большое окно.

## Две формы

| Капсула | Чёлка |
| --- | --- | --- |
| Отделена от края экрана. Подходит для постоянного компактного плеера и быстрых действий. | Примыкает к верхнему или нижнему краю и превращается в аккуратный динамический вырез. |

Форму можно менять из трея или сочетанием `Ctrl+Alt+L`. Положение сверху или снизу, ширина, высота, скругление, тень, прозрачность и тема настраиваются отдельно. В режиме «Авто» остров сам подстраивается под частоту выбранного монитора.

**«Полоска» и «Скрыть» — это режимы сворачивания, а не отдельные формы.** Их можно включить для выбранных приложений, когда остров перекрывает рабочую область. «Полоска» оставляет тонкий индикатор, «Скрыть» убирает остров полностью.

<p align="center">
  <img src="docs/banner.png" width="48%" alt="Плеер в раскрытом острове">
  <img src="docs/tabs/today.png" width="48%" alt="Главная вкладка DynamicIsland">
</p>

## Галерея

### Музыка без рывков

Плеер переживает короткую потерю медиасессии Windows при переключении трека. Название появляется сразу, обложка загружается отдельно, устаревшие ответы отбрасываются, а часы и погода не вспыхивают между песнями. Быстрые `next/prev` отвечают с первого кадра.

<p align="center">
  <img src="docs/tabs/controls.png" width="31%" alt="Управление громкостью и микрофоном">
  <img src="docs/tabs/weather.png" width="31%" alt="Прогноз погоды">
  <img src="docs/tray-menu.png" width="31%" alt="Меню DynamicIsland в трее">
</p>

### Все рабочие инструменты рядом

<table>
  <tr>
    <td align="center"><img src="docs/tabs/clipboard.png" width="100%" alt="История буфера"><br><sub><b>Буфер</b><br>Текст, изображения и файлы</sub></td>
    <td align="center"><img src="docs/tabs/shelf.png" width="100%" alt="Полка файлов"><br><sub><b>Полка</b><br>Перетащи и забери позже</sub></td>
    <td align="center"><img src="docs/tabs/text.png" width="100%" alt="Текстовые инструменты"><br><sub><b>Текст</b><br>Раскладка, JSON и QR</sub></td>
    <td align="center"><img src="docs/tabs/tools.png" width="100%" alt="Инструменты захвата"><br><sub><b>Инструменты</b><br>Снимок, OCR, видео и GIF</sub></td>
  </tr>
</table>

### Заметки как отдельное рабочее место

Папки, автосохранение через 700 мс, маркер, списки задач, масштаб, закрепление поверх окон и аккуратное меню «Ещё». Состояние сохранения видно прямо в редакторе.

<p align="center">
  <img src="docs/note-editor.png" width="48%" alt="Редактор заметок DynamicIsland">
  <img src="docs/note-menu.png" width="48%" alt="Меню редактора заметок">
</p>

### Скрытие в приложениях

Открой в трее пункт **«Скрытие в приложениях…»**, найди программу по названию или `.exe` и выбери режим. Остров можно скрыть полностью или оставить тонкую полоску. Список действует на все окна с таким именем, а служебные окна Windows фильтруются.

<p align="center">
  <img src="docs/app-picker.png" width="48%" alt="Выбор приложений для скрытия острова">
  <img src="docs/behavior.png" width="48%" alt="Настройки поведения и частоты кадров">
</p>

### Настройка внешнего вида

Тёмная и светлая тема, палитра с прозрачностью, акцент из обложки, предпросмотр трёх состояний, поиск параметров и управление с клавиатуры.

<p align="center">
  <img src="docs/settings.png" width="48%" alt="Настройки внешнего вида">
  <img src="docs/palette.png" width="48%" alt="Палитра DynamicIsland">
</p>

## Возможности 3.0

- Цель отрисовки 120 FPS, режимы 60, 120 и «Авто», кэш Direct2D и пауза в покое.
- Плеер, обложки, прогресс, текст песни и управление системной медиасессией.
- Буфер обмена, полка файлов, исправление раскладки, форматирование JSON и QR-коды.
- Заметки, таймеры, напоминания, закрепление и быстрый поиск по настройкам.
- Снимки экрана, OCR, распознавание QR, запись видео и GIF.
- Погода по часам, осадки, ветер, закат и акцент, который меняется вместе с обложкой.
- Горячие клавиши, трей, сквозной режим, автозапуск и повторное открытие настроек.
- Новая иконка заката и звуковой волны во всех размерах Windows, в EXE, трее и установщике.

## Установка

Для версии 3.0.0 нужны Windows 10 x64 от сборки 19041 или Windows 11, Direct3D 12 и Microsoft Visual C++ Redistributable x64. Если runtime ещё не установлен, скачай [официальный пакет Microsoft](https://aka.ms/vs/17/release/vc_redist.x64.exe).

- **Установщик** [DynamicIsland-3.0.0-setup.exe](https://github.com/FSDITM/DynamicIsland/releases/download/v3.0.0/DynamicIsland-3.0.0-setup.exe) ставит программу для текущего пользователя и добавляет ярлык в меню «Пуск».
- **Portable** [DynamicIsland-3.0.0-win-x64.zip](https://github.com/FSDITM/DynamicIsland/releases/download/v3.0.0/DynamicIsland-3.0.0-win-x64.zip) распаковывается в отдельную папку и запускается через `DynamicIsland.exe`.
- Контрольные суммы лежат в [DynamicIsland-3.0.0-SHA256.txt](https://github.com/FSDITM/DynamicIsland/releases/download/v3.0.0/DynamicIsland-3.0.0-SHA256.txt).

При обновлении через установщик закрой остров через «Выйти» в трее. При повторном запуске EXE открываются настройки уже работающего экземпляра.

## Быстрые клавиши

| Действие | Сочетание по умолчанию |
| --- | --- |
| Показать или скрыть остров | `Ctrl+Alt+D` |
| Сменить форму | `Ctrl+Alt+L` |
| Открыть быстрые команды | `Alt+Space` |
| Снять область экрана | `Ctrl+Alt+A` |
| Начать или остановить запись | `Ctrl+Alt+R` |
| Распознать текст или QR-код | `Ctrl+Alt+T` или `Ctrl+Alt+Q` |
| Взять цвет с экрана | `Ctrl+Alt+C` |
| Вставить без оформления | `Ctrl+Alt+V` |

Занятое сочетание можно заменить в разделе «Горячие клавиши». В меню трея показываются только доступные команды.

## Сборка

Установи [Rust stable](https://rustup.rs/) для `x86_64-pc-windows-msvc`, Visual Studio Build Tools с компонентами C++ и Windows SDK. Выполни из корня репозитория в PowerShell.

```powershell
cargo fmt --all -- --check
cargo test --workspace --release --locked
cargo build --release --locked
.\target\release\DynamicIsland.exe --settings
```

Для установщика нужен [Inno Setup 6](https://jrsoftware.org/isdl.php):

```powershell
ISCC.exe installer\DynamicIsland.iss
```

## Структура проекта

- `native/main.rs`, `platform.rs` и `platform/tray.rs` управляют окнами, вводом и треем.
- `native/gpu.rs`, `native/motion.rs` и `native/ui/` отвечают за Direct3D 12, DirectComposition, анимацию и вкладки.
- `native/prefs.rs` и `native/tools/` содержат настройки, редактор заметок и инструменты захвата.
- `native/services/` и `native/capture/` обслуживают медиасессию, погоду, уведомления, буфер и полку.
- `src/DynamicIsland.App/Resources` хранит иконку и шрифты Rubik, встроенные в EXE.

## Лицензия и благодарности

Проект распространяется по [MIT License](LICENSE). Идея и первая реализация — [DynamicWin](https://github.com/FlorianButz/DynamicWin). Шрифт [Rubik](https://github.com/googlefonts/rubik) используется по SIL Open Font License.

<p align="center"><sub>Сделано для Windows, чтобы нужное было рядом, а рабочий стол оставался чистым.</sub></p>

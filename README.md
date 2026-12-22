<div align="center">

<img src="docs/hero.png" width="100%" alt="DynamicIsland 3.0 — остров и плеер">

<p>
  <a href="https://github.com/FSDITM/DynamicIsland/releases/latest"><strong>Скачать 3.0.0</strong></a>
  ·
  <a href="https://github.com/FSDITM/DynamicIsland/releases">Все релизы</a>
  ·
  <a href="#возможности">Возможности</a>
  ·
  <a href="#сборка">Сборка</a>
</p>

<p><sub>Windows 10 x64 (19041+) и Windows 11 · Rust · Direct3D 12 · DirectComposition</sub></p>

</div>

DynamicIsland — компактный оверлей для Windows. Он показывает музыку, часы и погоду у края экрана, а рядом держит заметки, буфер обмена, полку файлов, захват экрана и быстрые команды.

Здесь две формы. **Капсула** отделена от края и подходит для постоянного плеера. **Чёлка** примыкает к верхнему или нижнему краю и освобождает больше места на рабочем столе. Обе формы используют один и тот же интерфейс и переключаются без перезапуска.

## Две формы

| Капсула | Чёлка сверху | Чёлка снизу |
| --- | --- | --- |
| <img src="docs/forms/capsule-rest.png" alt="Капсула в компактном состоянии"> | <img src="docs/forms/notch-top-rest.png" alt="Чёлка у верхнего края"> | <img src="docs/forms/notch-bottom-rest.png" alt="Чёлка у нижнего края"> |
| Отступ от края, мягкая тень, постоянный компактный вид. | Примыкает к верхнему краю. | Примыкает к нижнему краю. |

Во время музыки каждая форма раскрывает один и тот же плеер.

<p align="center">
  <img src="docs/forms/capsule-playing.png" width="32%" alt="Плеер в капсуле">
  <img src="docs/forms/notch-top-playing.png" width="32%" alt="Плеер в верхней чёлке">
  <img src="docs/forms/notch-bottom-playing.png" width="32%" alt="Плеер в нижней чёлке">
</p>

Переключение формы доступно из трея, в **Настройки → Внешний вид → Форма острова** и по <code>Ctrl+Alt+L</code>.

> **«Полоска» и «Скрыть» — не третья и четвёртая формы.** Это режимы сворачивания, которые можно назначить отдельным приложениям, когда они перекрывают область острова. «Полоска» оставляет тонкий индикатор, «Скрыть» убирает остров полностью.

## Возможности

### Музыка без рывков

- Название трека обновляется сразу, обложка загружается отдельно.
- Короткая потеря медиасессии Windows при <code>next/prev</code> не показывает промежуточные часы и погоду.
- Устаревшие ответы отбрасываются, очередь быстрых нажатий не теряется.
- Есть прогресс, перемотка, громкость и текст песни.

<p align="center">
  <img src="docs/tabs/controls.png" width="31%" alt="Управление звуком">
  <img src="docs/tabs/weather.png" width="31%" alt="Погода">
  <img src="docs/tray-menu.png" width="31%" alt="Меню в системном трее">
</p>

### Не только остров

<p align="center">
  <img src="docs/tabs/clipboard.png" width="48%" alt="История буфера обмена">
  <img src="docs/tabs/shelf.png" width="48%" alt="Полка файлов">
</p>

<p align="center">
  <img src="docs/tabs/text.png" width="48%" alt="Инструменты текста">
  <img src="docs/tabs/tools.png" width="48%" alt="Снимок, OCR, видео и GIF">
</p>

- **Буфер** хранит текст, изображения и файлы.
- **Полка** принимает файлы перетаскиванием и позволяет забрать их позже.
- **Текст** исправляет раскладку, меняет регистр, форматирует JSON и создаёт QR-коды.
- **Инструменты** делают снимки, распознают текст и QR, записывают видео и GIF.
- **Погода** показывает прогноз по часам, осадки, ветер и время заката.
- **Сообщения, таймеры и напоминания** появляются компактными уведомлениями.

### Заметки как отдельное рабочее место

Папки, автосохранение через 700 мс, маркер, списки задач, масштаб, закрепление поверх окон и меню «Ещё». Состояние сохранения видно прямо в редакторе.

<p align="center">
  <img src="docs/note-editor.png" width="48%" alt="Редактор заметок">
  <img src="docs/note-menu.png" width="48%" alt="Меню редактора заметок">
</p>

### Скрытие в приложениях

В трее открой **«Скрытие в приложениях…»** или перейди в **Настройки → Поведение → Выбрать приложения**. Поиск работает по названию и имени <code>.exe</code>, в списке есть иконки запущенных программ. Для каждого приложения выбирается «Полоска» или «Скрыть».

<p align="center">
  <img src="docs/app-picker.png" width="48%" alt="Выбор приложений для скрытия острова">
  <img src="docs/behavior.png" width="48%" alt="Поведение и частота отрисовки">
</p>

### Настройки и внешний вид

Тёмная и светлая тема, палитра с прозрачностью, акцент из обложки, предпросмотр трёх состояний, поиск параметров и управление с клавиатуры.

<p align="center">
  <img src="docs/settings.png" width="48%" alt="Настройки внешнего вида">
  <img src="docs/palette.png" width="48%" alt="Палитра DynamicIsland">
</p>

Иконка 3.0 — закат и звуковая волна. Она встроена в EXE, установщик, ярлык «Пуск», трей и окна настроек.

## Плавность

Цель отрисовки — 120 FPS. Доступны режимы 60, 120 и «Авто», Direct2D-кэш и пауза в покое. «Авто» ориентируется на частоту выбранного монитора. На дисплее 60 Гц Windows физически покажет не больше 60 разных кадров в секунду, но анимация острова не привязана к задержке медиасессии.

В разделе **Поведение → Частота анимации** можно выбрать режим. Фактическая скорость движения отображается в **Содержимое → Частота кадров**.

## Установка

Для 3.0.0 нужны Windows 10 x64 от сборки 19041 или Windows 11, Direct3D 12 и Microsoft Visual C++ Redistributable x64. Если runtime не установлен, скачай [официальный пакет Microsoft](https://aka.ms/vs/17/release/vc_redist.x64.exe).

- **Установщик** [DynamicIsland-3.0.0-setup.exe](https://github.com/FSDITM/DynamicIsland/releases/download/v3.0.0/DynamicIsland-3.0.0-setup.exe) ставит программу для текущего пользователя и добавляет ярлык в меню «Пуск».
- **Portable** [DynamicIsland-3.0.0-win-x64.zip](https://github.com/FSDITM/DynamicIsland/releases/download/v3.0.0/DynamicIsland-3.0.0-win-x64.zip) распаковывается в отдельную папку и запускается через <code>DynamicIsland.exe</code>.
- **SHA-256** [DynamicIsland-3.0.0-SHA256.txt](https://github.com/FSDITM/DynamicIsland/releases/download/v3.0.0/DynamicIsland-3.0.0-SHA256.txt).

Установщик не подписан цифровым сертификатом. При обновлении закрой остров через «Выйти» в трее. Повторный запуск EXE открывает настройки уже работающего экземпляра.

## Быстрые клавиши

| Действие | Сочетание по умолчанию |
| --- | --- |
| Показать или скрыть остров | <code>Ctrl+Alt+D</code> |
| Сменить форму | <code>Ctrl+Alt+L</code> |
| Открыть быстрые команды | <code>Alt+Space</code> |
| Снять область экрана | <code>Ctrl+Alt+A</code> |
| Начать или остановить запись | <code>Ctrl+Alt+R</code> |
| Распознать текст или QR-код | <code>Ctrl+Alt+T</code> или <code>Ctrl+Alt+Q</code> |
| Взять цвет с экрана | <code>Ctrl+Alt+C</code> |
| Вставить без оформления | <code>Ctrl+Alt+V</code> |

Занятое сочетание можно заменить в разделе «Горячие клавиши». В меню трея показываются только доступные команды.

## Сборка

Установи [Rust stable](https://rustup.rs/) для <code>x86_64-pc-windows-msvc</code>, Visual Studio Build Tools с компонентами C++ и Windows SDK. Выполни из корня репозитория в PowerShell.

<pre><code>cargo fmt --all -- --check
cargo test --workspace --release --locked
cargo build --release --locked
.\target\release\DynamicIsland.exe --settings</code></pre>

Для установщика нужен [Inno Setup 6](https://jrsoftware.org/isdl.php):

<pre><code>ISCC.exe installer\DynamicIsland.iss</code></pre>

Полезные проверки после сборки:

<pre><code>.\target\release\DynamicIsland.exe --mediatest
.\target\release\DynamicIsland.exe --featuretest target\feature-report.txt
.\target\release\DynamicIsland.exe --snapshot target\snapshots</code></pre>

## Структура проекта

- <code>native/main.rs</code>, <code>platform.rs</code> и <code>platform/tray.rs</code> управляют окнами, вводом и треем.
- <code>native/gpu.rs</code>, <code>native/motion.rs</code> и <code>native/ui/</code> отвечают за Direct3D 12, DirectComposition, анимацию и вкладки.
- <code>native/prefs.rs</code> и <code>native/tools/</code> содержат настройки, редактор заметок и инструменты захвата.
- <code>native/services/</code> и <code>native/capture/</code> обслуживают медиасессию, погоду, уведомления, буфер и полку.
- <code>src/DynamicIsland.App/Resources</code> хранит иконку и шрифты Rubik, встроенные в EXE.

## Лицензия

[MIT License](LICENSE). Идея и первая реализация — [DynamicWin](https://github.com/FlorianButz/DynamicWin). Шрифт [Rubik](https://github.com/googlefonts/rubik) используется по SIL Open Font License.

<div align="center"><sub>Сделано для Windows, чтобы нужное было рядом, а рабочий стол оставался чистым.</sub></div>

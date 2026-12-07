# Language packs / Языковые пакеты

**English** — Russian and English are built into PENTAFRAME. Any other language is one JSON file.

**Quickest: let the farm's AI do it.** In the console (panel, Telegram or `pf`): `/translate es` — the connected AI translates every text, 40 at a time, and saves `lang/es.json` on the main computer (a copy goes into the cluster, so every control computer has it). The share grows in Settings → Languages; the bot writes when it is done. Run it again after an update to translate only the new texts — or let the farm do it: languages the AI translated are topped up by the AI itself after every update, when an AI is connected. In the panel: Settings → Languages → type the code → *Translate with the AI*.

By hand:

1. Take [`TEMPLATE.json`](TEMPLATE.json) (or, newest for your farm: panel → Settings → Languages → *Download the translation template*).
2. Fill in `code` (`es`, `fr`, `de`, `zh`, `pt-br`…), `name` (the language's own name: `Español`) and `author`.
3. For every entry of `strings`, write the translation into `text`. `key`, `ru`, `en` and `where` are for reference — do not change them.
   - Keep `{1}`, `{2}`… (names and numbers go there), emoji, `/commands`, `@names`, paths and code as they are.
   - Leave `text` empty where you are not sure: that text stays in `fallback` (`en` or `ru`).
   - An AI can do it: give it this file and say "fill every text with the Spanish translation, keep placeholders".
4. Upload: panel → Settings → Languages → *Upload a translation* (or put `<code>.json` into `/var/lib/pf-registry/lang/` on the main computer).
5. Pick it: the language list in the panel, `/lang es` in Telegram, `PF_LANG=es pf /help` in a terminal. The assistant (AI) answers in it too.

After a farm update new texts appear in English until translated: *finish* next to the language downloads the template with your translations already in it.

`where`: `panel` — the web panel (key: the Russian original); `panel-message` — a farm message shown in the panel; `tgcmd.rs`, `telegram.rs`, `console.rs`, `main.rs`… — the Telegram bot, the console (panel, `pf`), the farm's messages (key: the English text). Sharing a finished pack as a pull request into this folder is welcome.

---

**Русский** — русский и английский встроены в PENTAFRAME. Любой другой язык — один JSON-файл.

**Быстрее всего — силами ИИ фермы.** В консоли (панель, Telegram или `pf`): `/translate es` — подключённый ИИ переведёт все тексты частями по 40 и сохранит `lang/es.json` на главном компьютере (копия — в кластере, чтобы язык был у всех управляющих компьютеров). Процент растёт в «Настройки → Языки», бот напишет, когда закончит. После обновления та же команда переведёт только новые тексты, а можно ничего не делать: языки, переведённые ИИ, после каждого обновления ИИ доводит сам, если он подключён. В панели: «Настройки → Языки» → код → «Перевести силами ИИ».

Вручную:

1. Возьмите [`TEMPLATE.json`](TEMPLATE.json) (или самый свежий для вашей фермы: панель → Настройки → Языки → «Скачать шаблон для перевода»).
2. Заполните `code` (`es`, `fr`, `de`, `zh`, `pt-br`…), `name` (название языка на нём самом: `Español`) и `author`.
3. В каждой записи `strings` впишите перевод в `text`. `key`, `ru`, `en` и `where` — для справки, их не менять.
   - `{1}`, `{2}`… (туда подставляются имена и числа), эмодзи, `/команды`, `@имена`, пути и код — оставить как есть.
   - Не уверены — оставьте `text` пустым: этот текст останется на языке `fallback` (`en` или `ru`).
   - Можно поручить ИИ: дайте ему файл и скажите «заполни все text переводом на испанский, плейсхолдеры не трогай».
4. Загрузите: панель → Настройки → Языки → «Загрузить перевод» (или положите `<code>.json` в `/var/lib/pf-registry/lang/` на главном компьютере).
5. Выберите: список языков в панели, `/lang es` в Telegram, `PF_LANG=es pf /help` в терминале. Ассистент (ИИ) тоже отвечает на нём.

После обновления фермы новые тексты будут по-английски, пока их не перевели: «доперевести» рядом с языком скачивает шаблон уже с вашими переводами.

`where`: `panel` — веб-панель (ключ — русский оригинал); `panel-message` — сообщение фермы в панели; `tgcmd.rs`, `telegram.rs`, `console.rs`, `main.rs`… — бот Telegram, консоль (панель, `pf`), сообщения фермы (ключ — английский текст). Готовый пакет можно прислать pull request'ом в эту папку.

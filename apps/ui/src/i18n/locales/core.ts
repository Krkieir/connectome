import type { LocaleDict } from "../index";

const ru = {
  // Common
  newChat: "Новый чат",
  close: "Закрыть",
  hide: "Скрыть",
  create: "Создать",
  save: "Сохранить",
  more: "Ещё",
  settings: "Настройки",
  filters: "Фильтры",
  reset: "Сбросить",
  resetFilters: "Сбросить фильтры",
  loading: "Загрузка…",
  connectService: "Подключить сервис",

  // App errors & toasts
  noAiModelConfigured:
    "Модель AI ещё не подключена. Добавьте её в «Настройки», раздел «Модели AI».",
  pickResponder: "Выберите, кто отвечает, или добавьте модель в настройках",
  signInFirst: "Сначала войдите в {label}",
  installFirst: "Сначала установите {label}",
  agentReplying: "{label} отвечает…",
  replySavedInCopy: "Ответ сохранён в копии чата, исходный не изменён",
  replyAdded: "Ответ добавлен в чат",
  specifyTagInOptions: "Укажите в параметрах ответа, какой тег поставить",
  failedToGetReply: "Не удалось получить ответ. {error}",

  // Gemini pane notices & actions
  signInGoogleToOpen: "Войдите в Google, и чат откроется",
  questionCopied: "Вопрос скопирован: вставьте его через Ctrl+V",
  contextCopied: "Контекст скопирован: вставьте его через Ctrl+V",
  textCopied: "Текст скопирован: вставьте его через Ctrl+V",
  saving: "Сохраняю…",
  savedToArchive: "Сохранено в архив",
  archiveAlreadyFresh: "В архиве уже свежая версия",
  openedOldCopy: "Открыта прежняя копия: сохранить свежую не удалось. {reason}",
  geminiNotArchived: "Чат из Gemini не попал в архив. {reason}",
  pageUrl: "Адрес открытой страницы",
  saveChatToArchive: "Сохранить чат в архив",
  newGeminiChat: "Новый чат Gemini",
  contextFromArchive: "Взять контекст из архива",
  contextFromArchiveHint: "Скопирует выбранный чат",
  saveAndShowInGraph: "Сохранить и показать в графе",
  geminiChatsList: "Список чатов Gemini",
  geminiOriginalView: "Оригинальный вид Gemini",
  continueInNewGeminiChat: "Продолжить в новом чате Gemini",
  continueInNewGeminiChatHint: "Переписка скопируется, её нужно вставить",
  chatMissingInGemini:
    "Чат «{title}» не найден в этом аккаунте Gemini. Возможно, он удалён. Копия в архиве цела.",
  openCopy: "Открыть копию",
  newChatWithContext: "Новый чат с контекстом",
  pickContextChatHint: "Какой чат взять как контекст?",

  // Sync status
  selectArchiveFolder: "Выберите папку архива",
  syncProgress: "Обновляю: {current} из {total}",
  searchingNewChats: "Ищу новые чаты…",
  signInNeeded: "Нужен вход: {provider}",
  syncPaused: "Обновление остановлено",
  checkProvider: "Проверьте {provider}",
  servicesConnected: "Сервисы подключены",
  updatedAgo: "Обновлено {ago}",

  // Topbar & chat menu
  archive: "Архив",
  openMenu: "Открыть меню",
  backToArchive: "Назад в архив",
  backToPrevChat: "Назад к предыдущему чату",
  searchOrAsk: "Найти или спросить",
  pin: "Закрепить",
  unpin: "Открепить",
  download: "Скачать",
  markdownWithMedia: "Markdown с медиа",
  markdownWithMediaHint: "Архив .zip, подходит для Obsidian",
  webPage: "Веб-страница",
  includeThinking: "С рассуждениями модели",
  includeImages: "С картинками",
  notesLinksDetails: "Заметки, связи и сведения",

  // Composer placeholders
  messageForAgent: "Сообщение для {label}…",
  continueConversation: "Продолжите разговор…",
  continueInCopy: "Продолжить с AI в копии этого чата…",
  askFollowUp: "Уточните или спросите ещё…",

  // Small dialogs
  newProject: "Новый проект",
  namePlaceholder: "Название",
  projectNameLabel: "Название проекта",
  authTokenRequired: "Требуется токен доступа",
  authTokenHelpBefore: "Введите Bearer-токен сервера: он задан в ",
  authTokenHelpMiddle: " или записан в ",
  authTokenHelpAfter: ".",
  tokenPlaceholder: "Токен",
  saveAndConnect: "Сохранить и подключиться",

  // Sidebar
  home: "Главная",
  goHome: "На главную",
  expandSidebar: "Развернуть панель",
  collapseSidebar: "Свернуть панель",
  searchOrAskCtrlK: "Найти или спросить (Ctrl+K)",
  sections: "Разделы",
  projects: "Проекты",
  addProjects: "Добавить проекты",
  sortIntoProjects: "Разобрать чаты по проектам",
  sortIntoProjectsHint: "AI предложит, вы подтвердите",
  projectsEmptyHint: "Соберите чаты об одном деле в проект.",
  collapse: "Свернуть",
  moreCount: "Ещё {count}",
  pinned: "Закреплённые",
  allChatsInArchive: "Все чаты в архиве",
  sourcesAndSync: "Источники и обновление",
  stopSync: "Остановить обновление",
  syncAll: "Обновить всё",

  // HomePage
  homeAriaLabel: "Главная страница Connectome",
  emptyTitle: "Здесь вырастет ваша память",
  emptyDesc:
    "Каждый разговор с ИИ станет нейроном в этой сети. Архив хранится только на вашем компьютере.",
  loadingChats: "Загружаю чаты…",
  oneMemory: "Одна память.",
  heroSubtitleSuffix: "Каждая крупная точка — чат, нажмите на неё, чтобы открыть.",
  findByTagTitle: "Найти чаты с тегом #{tag}",

  // SearchModal
  pickChatTitle: "Выбор чата",
  searchPlaceholder: "Найти чат или спросить архив…",
  searchInOtherBranches: "Искать и в других вариантах ответов",
  searchInThinking: "Искать в рассуждениях модели",
  chatsLabel: "Чаты",
  recentLabel: "Недавние",
  searching: "Ищу…",
  noChatsFound: "Чатов с таким текстом нет",
  askTargetTitle: "Спросить {target}: «{text}»",
  askGeminiHint: "Без доступа к архиву. Вопрос скопируется, вставьте его в чат",
  askAiHint: "Ответит по вашему архиву и покажет источники",

  // ArchiveView & ArchiveList
  modeList: "Список",
  modeGraph: "Граф",
  modeMedia: "Медиа",
  modeStats: "Статистика",
  archiveViewAria: "Вид архива",
  projectNoDescription:
    "{kind} без описания. Добавьте его, чтобы новые чаты точнее попадали сюда.",
  configure: "Настроить",
  loadingGraph: "Загрузка графа…",
  loadingMedia: "Загрузка медиа…",
  loadingStats: "Загрузка статистики…",
  archiveEmptyTitle: "Архив пока пуст",
  noMatchingChatsTitle: "Таких чатов нет",
  archiveEmptyDesc: "Подключите сервис, и ваши переписки появятся здесь.",
  noMatchingChatsDesc: "Попробуйте ослабить фильтры.",
  pinnedLabel: "Закреплён",
  attachmentsLabel: "Вложения",
  showMore: "Показать ещё {count}",

  // FilterBar & archiveFilter
  projectLabel: "Проект",
  allProjects: "Все проекты",
  periodLabel: "Период",
  allServices: "Все сервисы",
  serviceLabel: "Сервис",
  accountLabel: "Аккаунт",
  tagLabel: "Тег",
  allTags: "Все теги",
  periodAll: "Всё время",
  period7d: "7 дней",
  period30d: "30 дней",
  period90d: "90 дней",
  period1y: "Год",

  // BrainField
  messagesShort: "{count} сообщ.",
  brainCanvasAria: "Трёхмерная карта чатов: каждая крупная точка — один разговор",

  // Providers
  sourceMyActivityOnly: "Только MyActivity",
  sourceSessionSync: "Синхронизация (сессия)",
  sourceLocalArchiveReadOnly: "Локальный архив (read-only)",
  providerOther: "Другое",

  // Dictation
  dictationUnsupported: "Голосовой ввод здесь не поддерживается",
  dictationMicError: "Не удалось включить микрофон",

  // Gemini context export
  contextRoleUser: "Я",
  contextRoleAi: "ИИ",
  contextHeader: "Контекст из моего архива, чат «{title}»:",

  // Elicitations fallbacks
  stepFallback: "Шаг {n}",
  checklistFallback: "Чек-лист",

  // API client errors & dialog titles
  pickArchiveFolder: "Выберите папку архива",
  pickFile: "Выберите файл",
  exportError: "Ошибка экспорта ({status})",
  geminiEmbeddedDesktopOnly: "Встроенный Gemini доступен только в десктопном приложении",
  geminiSaveDesktopOnly: "Сохранение из окна Gemini доступно только в десктопном приложении",
  loginError: "Ошибка входа в {provider}",
  loginTimeoutCdp: "Таймаут ожидания входа в {provider} через браузер (CDP).",
  installDesktopOnly: "Установка доступна только в десктопном приложении",
  cliLoginDesktopOnly: "Вход доступен только в десктопном приложении",
  cliLogoutDesktopOnly: "Выход доступен только в десктопном приложении",
  removeAccountDesktopOnly: "Удаление аккаунта доступно только в десктопном приложении",
  androidUpdateOnly: "Обновление из приложения доступно только на Android",
};

const en: Record<keyof typeof ru, string> = {
  // Common
  newChat: "New chat",
  close: "Close",
  hide: "Hide",
  create: "Create",
  save: "Save",
  more: "More",
  settings: "Settings",
  filters: "Filters",
  reset: "Reset",
  resetFilters: "Reset filters",
  loading: "Loading…",
  connectService: "Connect service",

  // App errors & toasts
  noAiModelConfigured:
    "No AI model is connected yet. Add one in Settings → AI Models.",
  pickResponder: "Choose who responds, or add a model in settings",
  signInFirst: "Sign in to {label} first",
  installFirst: "Install {label} first",
  agentReplying: "{label} is replying…",
  replySavedInCopy: "Reply saved in a copy of the chat; the original is unchanged",
  replyAdded: "Reply added to chat",
  specifyTagInOptions: "Specify which tag to apply in the reply options",
  failedToGetReply: "Failed to get a reply. {error}",

  // Gemini pane notices & actions
  signInGoogleToOpen: "Sign in to Google to open the chat",
  questionCopied: "Question copied: paste it with Ctrl+V",
  contextCopied: "Context copied: paste it with Ctrl+V",
  textCopied: "Text copied: paste it with Ctrl+V",
  saving: "Saving…",
  savedToArchive: "Saved to archive",
  archiveAlreadyFresh: "Archive already has the latest version",
  openedOldCopy: "Opened previous copy: failed to save the latest version. {reason}",
  geminiNotArchived: "Gemini chat was not saved to the archive. {reason}",
  pageUrl: "Current page URL",
  saveChatToArchive: "Save chat to archive",
  newGeminiChat: "New Gemini chat",
  contextFromArchive: "Take context from archive",
  contextFromArchiveHint: "Copies the selected chat",
  saveAndShowInGraph: "Save and show in graph",
  geminiChatsList: "Gemini chat list",
  geminiOriginalView: "Original Gemini view",
  continueInNewGeminiChat: "Continue in a new Gemini chat",
  continueInNewGeminiChatHint: "The conversation will be copied for you to paste",
  chatMissingInGemini:
    "Chat “{title}” was not found in this Gemini account. It may have been deleted. The archive copy is safe.",
  openCopy: "Open copy",
  newChatWithContext: "New chat with context",
  pickContextChatHint: "Which chat should be used as context?",

  // Sync status
  selectArchiveFolder: "Select archive folder",
  syncProgress: "Updating: {current} of {total}",
  searchingNewChats: "Looking for new chats…",
  signInNeeded: "Sign-in needed: {provider}",
  syncPaused: "Sync paused",
  checkProvider: "Check {provider}",
  servicesConnected: "Services connected",
  updatedAgo: "Updated {ago}",

  // Topbar & chat menu
  archive: "Archive",
  openMenu: "Open menu",
  backToArchive: "Back to archive",
  backToPrevChat: "Back to previous chat",
  searchOrAsk: "Search or ask",
  pin: "Pin",
  unpin: "Unpin",
  download: "Download",
  markdownWithMedia: "Markdown with media",
  markdownWithMediaHint: ".zip archive, works well with Obsidian",
  webPage: "Web page",
  includeThinking: "Include model reasoning",
  includeImages: "Include images",
  notesLinksDetails: "Notes, links, and details",

  // Composer placeholders
  messageForAgent: "Message {label}…",
  continueConversation: "Continue the conversation…",
  continueInCopy: "Continue with AI in a copy of this chat…",
  askFollowUp: "Clarify or ask a follow-up…",

  // Small dialogs
  newProject: "New project",
  namePlaceholder: "Name",
  projectNameLabel: "Project name",
  authTokenRequired: "Access token required",
  authTokenHelpBefore: "Enter the server Bearer token: it is set in ",
  authTokenHelpMiddle: " or saved in ",
  authTokenHelpAfter: ".",
  tokenPlaceholder: "Token",
  saveAndConnect: "Save and connect",

  // Sidebar
  home: "Home",
  goHome: "Go home",
  expandSidebar: "Expand sidebar",
  collapseSidebar: "Collapse sidebar",
  searchOrAskCtrlK: "Search or ask (Ctrl+K)",
  sections: "Sections",
  projects: "Projects",
  addProjects: "Add projects",
  sortIntoProjects: "Sort chats into projects",
  sortIntoProjectsHint: "AI suggests, you confirm",
  projectsEmptyHint: "Group chats about one topic into a project.",
  collapse: "Collapse",
  moreCount: "{count} more",
  pinned: "Pinned",
  allChatsInArchive: "All chats in archive",
  sourcesAndSync: "Sources and sync",
  stopSync: "Stop sync",
  syncAll: "Sync all",

  // HomePage
  homeAriaLabel: "Connectome home page",
  emptyTitle: "Your memory will grow here",
  emptyDesc:
    "Every AI conversation becomes a neuron in this network. The archive is stored only on your computer.",
  loadingChats: "Loading chats…",
  oneMemory: "One memory.",
  heroSubtitleSuffix: "Each large dot is a chat — click it to open.",
  findByTagTitle: "Find chats tagged #{tag}",

  // SearchModal
  pickChatTitle: "Choose a chat",
  searchPlaceholder: "Find a chat or ask the archive…",
  searchInOtherBranches: "Search other reply branches too",
  searchInThinking: "Search model reasoning",
  chatsLabel: "Chats",
  recentLabel: "Recent",
  searching: "Searching…",
  noChatsFound: "No chats match this query",
  askTargetTitle: "Ask {target}: “{text}”",
  askGeminiHint: "No archive access. The question will be copied for you to paste",
  askAiHint: "Answers from your archive and cites sources",

  // ArchiveView & ArchiveList
  modeList: "List",
  modeGraph: "Graph",
  modeMedia: "Media",
  modeStats: "Stats",
  archiveViewAria: "Archive view",
  projectNoDescription:
    "{kind} has no description yet. Add one so new chats match more accurately.",
  configure: "Configure",
  loadingGraph: "Loading graph…",
  loadingMedia: "Loading media…",
  loadingStats: "Loading stats…",
  archiveEmptyTitle: "The archive is empty",
  noMatchingChatsTitle: "No matching chats",
  archiveEmptyDesc: "Connect a service and your conversations will appear here.",
  noMatchingChatsDesc: "Try relaxing the filters.",
  pinnedLabel: "Pinned",
  attachmentsLabel: "Attachments",
  showMore: "Show {count} more",

  // FilterBar & archiveFilter
  projectLabel: "Project",
  allProjects: "All projects",
  periodLabel: "Period",
  allServices: "All services",
  serviceLabel: "Service",
  accountLabel: "Account",
  tagLabel: "Tag",
  allTags: "All tags",
  periodAll: "All time",
  period7d: "7 days",
  period30d: "30 days",
  period90d: "90 days",
  period1y: "1 year",

  // BrainField
  messagesShort: "{count} msgs",
  brainCanvasAria: "3D map of chats: each large dot represents a conversation",

  // Providers
  sourceMyActivityOnly: "MyActivity only",
  sourceSessionSync: "Sync (session)",
  sourceLocalArchiveReadOnly: "Local archive (read-only)",
  providerOther: "Other",

  // Dictation
  dictationUnsupported: "Voice input is not supported here",
  dictationMicError: "Could not enable the microphone",

  // Gemini context export
  contextRoleUser: "Me",
  contextRoleAi: "AI",
  contextHeader: "Context from my archive, chat “{title}”:",

  // Elicitations fallbacks
  stepFallback: "Step {n}",
  checklistFallback: "Checklist",

  // API client errors & dialog titles
  pickArchiveFolder: "Select archive folder",
  pickFile: "Select file",
  exportError: "Export failed ({status})",
  geminiEmbeddedDesktopOnly: "Embedded Gemini is available only in the desktop app",
  geminiSaveDesktopOnly: "Saving from the Gemini window is available only in the desktop app",
  loginError: "Failed to sign in to {provider}",
  loginTimeoutCdp: "Timed out waiting to sign in to {provider} via browser (CDP).",
  installDesktopOnly: "Installation is available only in the desktop app",
  cliLoginDesktopOnly: "Sign-in is available only in the desktop app",
  cliLogoutDesktopOnly: "Sign-out is available only in the desktop app",
  removeAccountDesktopOnly: "Removing accounts is available only in the desktop app",
  androidUpdateOnly: "In-app updates are available only on Android",
};

export const coreDict: LocaleDict<typeof ru> = { ru, en };

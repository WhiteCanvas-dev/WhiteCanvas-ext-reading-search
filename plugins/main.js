// reading-search (JS): 名前・フォルダ名・タグの読みで検索できるようにする（T383）。
//
// 読みを作って全文検索に入れるのは同じ Extension の Native（native/、bin/windows/plugin.exe）。
// この JS は次だけを受け持つ:
//   - 変わったメディアを Hook で受け、少しためてから Native に渡す（取り込み中は 1 件ずつ何万件も届くため）
//   - 設定の欄（type: "action"）の状態の文言とボタンを、表示言語で作る（Native では訳せない）
//   - 辞書が無いときに 1 度だけ案内を出す

var FLUSH_MS = 1500;
var NATIVE_TIMEOUT_MS = 30000;
var JAPANESE = /[\u3040-\u30ff\u3400-\u9fff\uf900-\ufaff\uff66-\uff9f]/;

var pending = {};        // 読みを作り直すメディアの ID
var pendingCount = 0;
var flushScheduled = false;

function t(key, params) {
  var s = app.i18n.t(key);
  if (params) {
    Object.keys(params).forEach(function (k) {
      s = s.split('{' + k + '}').join(String(params[k]));
    });
  }
  return s;
}

/** 全件を作り終えたとき・無いものだけ作り終えたとき・失敗したときの通知の文言（Native が出す） */
function texts() {
  return {
    builtTitle: t('readingSearch.notify.builtTitle'),
    builtBody: t('readingSearch.notify.builtBody'),
    failedTitle: t('readingSearch.notify.failedTitle'),
    // 「読みが無いものだけ作る」を終えたとき（T387）
    missingTitle: t('readingSearch.notify.addedTitle'),
    missingBody: t('readingSearch.notify.addedBody'),
  };
}

function native(method, params) {
  return app.native.call(method, params || {}, { timeoutMs: NATIVE_TIMEOUT_MS });
}

function queue(ids) {
  for (var i = 0; i < ids.length; i++) {
    var id = ids[i];
    if (typeof id === 'string' && id && !pending[id]) {
      pending[id] = true;
      pendingCount++;
    }
  }
  if (pendingCount > 0 && !flushScheduled) {
    flushScheduled = true;
    app.timer.after(FLUSH_MS, { kind: 'flush' });
  }
}

function flush() {
  flushScheduled = false;
  var ids = Object.keys(pending);
  pending = {};
  pendingCount = 0;
  if (ids.length === 0) return;
  try {
    native('reading/update', { mediaIds: ids });
  } catch (e) {
    console.error('reading-search: update failed: ' + e);
  }
}

app.hooks.register('app-started', function () {
  var r;
  try {
    r = native('reading/start', { texts: texts() });
  } catch (e) {
    console.error('reading-search: start failed: ' + e);
    return;
  }
  // 辞書が無ければ、1 度だけ取ってくる場所を知らせる（起動のたびに出すとうるさいので）
  if (r && r.dictionary === false && !app.storage.get('missingNotified')) {
    app.storage.set('missingNotified', true);
    app.notify.post({ type: 'info', title: t('readingSearch.notify.missingTitle'), body: t('readingSearch.notify.missingBody') });
  }
});

app.hooks.register('timer', function (payload) {
  if (payload && payload.meta && payload.meta.kind === 'flush') flush();
});

// 新しく入ったメディア・名前が変わったメディア
app.hooks.register('media-indexed', function (payload) {
  if (payload && payload.mediaId) queue([payload.mediaId]);
});
app.hooks.register('media-moved', function (payload) {
  if (payload && payload.mediaId) queue([payload.mediaId]);
});

// タグを付けた・外した（タグの削除・まとめも）
app.hooks.register('tags-changed', function (payload) {
  if (payload && payload.mediaIds) queue(payload.mediaIds);
});

// フォルダの名前が変わった（監視で拾ったもの）
app.hooks.register('folder-renamed', function (payload) {
  if (payload && payload.mediaIds) queue(payload.mediaIds);
});

// タグの名前が変わった。前後どちらにも日本語が無ければ読みは変わらないので何もしない
// （AI のタグは英語が多く、何万件にも付いていることがある）
app.hooks.register('tag-renamed', function (payload) {
  if (!payload || !payload.tagId) return;
  if (!JAPANESE.test(payload.oldName || '') && !JAPANESE.test(payload.newName || '')) return;
  try {
    native('reading/updateQuery', { query: 'tag:' + payload.tagId });
  } catch (e) {
    console.error('reading-search: tag rename failed: ' + e);
  }
});

function pad(n) {
  return n < 10 ? '0' + n : String(n);
}

function formatDate(secs) {
  var d = new Date(secs * 1000);
  return d.getFullYear() + '-' + pad(d.getMonth() + 1) + '-' + pad(d.getDate()) + ' ' + pad(d.getHours()) + ':' + pad(d.getMinutes());
}

function formatCount(n) {
  return String(n).replace(/\B(?=(\d{3})+(?!\d))/g, ',');
}

// 設定の欄の状態（ExtSettingAction が 1 秒ごとに読む）
app.ext.provide('readingSearch.status', function () {
  var s = native('reading/status', {});
  var busy = s.phase !== 'idle' || s.pending > 0;
  var text;
  if (s.phase === 'downloading') {
    var percent = s.total > 0 ? Math.floor((s.done * 100) / s.total) : 0;
    text = t('readingSearch.status.downloading', { percent: percent });
  } else if (s.phase === 'building') {
    text = s.total > 0
      ? t('readingSearch.status.building', { done: formatCount(s.done), total: formatCount(s.total) })
      : t('readingSearch.status.buildingStart');
  } else if (s.phase === 'updating' || (s.pending > 0 && s.dictionary)) {
    text = t('readingSearch.status.updating');
  } else if (s.error) {
    text = t('readingSearch.status.error', { message: s.error });
  } else if (!s.dictionary) {
    text = t('readingSearch.status.missing', { size: Math.round(s.dictionarySize / 1000000) });
  } else if (s.builtAt && s.upToDate) {
    text = t('readingSearch.status.ready', { name: s.dictionaryName, count: formatCount(s.builtCount || 0), date: formatDate(s.builtAt) });
  } else {
    text = t('readingSearch.status.readyNotBuilt', { name: s.dictionaryName });
  }
  var buttons = [];
  if (!busy) {
    if (!s.dictionary) {
      buttons.push({ id: 'download', label: t('readingSearch.button.download') });
    } else {
      // 全件を作ったあとだけ「無いものだけ」を出す（作る前は全件を作るのと同じなので）
      if (s.builtAt && s.upToDate) buttons.push({ id: 'missing', label: t('readingSearch.button.missing') });
      buttons.push({ id: 'rebuild', label: t('readingSearch.button.rebuild') });
    }
  }
  return { text: text, busy: busy, error: !busy && !!s.error, buttons: buttons };
});

// 設定の欄のボタン
app.ext.provide('readingSearch.action', function (params) {
  var button = params && params.button;
  if (button === 'download') return native('reading/download', { texts: texts() });
  if (button === 'rebuild') return native('reading/rebuild', { texts: texts() });
  if (button === 'missing') return native('reading/missing', { texts: texts() });
  throw new Error('unknown button: ' + button);
});

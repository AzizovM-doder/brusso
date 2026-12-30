// The objects a Bruno script sees. `__input` is the JSON state from Rust and
// `__host(op, arg)` reaches back into it. Nothing else leaves the sandbox.
(function () {
  const host = globalThis.__host;
  const state = JSON.parse(globalThis.__input);
  delete globalThis.__host;
  delete globalThis.__input;

  const results = [];
  const logs = [];
  const errors = [];
  const pending = [];
  const flow = { nextSet: false, next: null, skip: false, stop: false };
  const scopes = state.vars;

  const has = (object, key) => Object.prototype.hasOwnProperty.call(object, key);
  const clone = (value) => (value === undefined ? undefined : JSON.parse(JSON.stringify(value)));
  const parseJson = (text) => {
    try {
      return JSON.parse(text);
    } catch (e) {
      return text;
    }
  };
  const show = (value) => {
    if (typeof value === 'string') return value;
    if (value instanceof Error) return value.name + ': ' + value.message;
    try {
      const json = JSON.stringify(value);
      return json === undefined ? String(value) : json;
    } catch (e) {
      return String(value);
    }
  };

  const write = (level) => (...args) => {
    if (logs.length < 1000) logs.push({ level, text: args.map(show).join(' ').slice(0, 20000) });
  };
  globalThis.console = {
    log: write('log'),
    info: write('info'),
    warn: write('warn'),
    error: write('error'),
    debug: write('debug'),
    trace: write('debug')
  };

  // ---- small web APIs ----------------------------------------------------
  const B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
  globalThis.btoa = (input) => {
    const text = String(input);
    let out = '';
    for (let i = 0; i < text.length; i += 3) {
      const bytes = [text.charCodeAt(i), text.charCodeAt(i + 1), text.charCodeAt(i + 2)];
      if (bytes.some((b) => b > 255)) throw new Error('btoa: character outside Latin-1');
      const n = (bytes[0] << 16) | ((bytes[1] || 0) << 8) | (bytes[2] || 0);
      out += B64[n >> 18] + B64[(n >> 12) & 63];
      out += i + 1 < text.length ? B64[(n >> 6) & 63] : '=';
      out += i + 2 < text.length ? B64[n & 63] : '=';
    }
    return out;
  };
  globalThis.atob = (input) => {
    const text = String(input).replace(/[\s=]/g, '').replace(/-/g, '+').replace(/_/g, '/');
    let out = '';
    let buffer = 0;
    let bits = 0;
    for (const c of text) {
      const v = B64.indexOf(c);
      if (v < 0) throw new Error('atob: invalid base64');
      buffer = ((buffer << 6) | v) & 0xffffff;
      bits += 6;
      if (bits >= 8) {
        bits -= 8;
        out += String.fromCharCode((buffer >> bits) & 255);
      }
    }
    return out;
  };
  const utf8 = (text) => unescape(encodeURIComponent(text));
  const fromUtf8 = (binary) => decodeURIComponent(escape(binary));
  globalThis.Buffer = {
    from(value, encoding) {
      let binary;
      if (encoding === 'base64' || encoding === 'base64url') binary = atob(value);
      else if (encoding === 'hex') binary = String(value).replace(/../g, (h) => String.fromCharCode(parseInt(h, 16)));
      else if (typeof value === 'string') binary = utf8(value);
      else binary = String.fromCharCode(...value);
      return {
        length: binary.length,
        toString(out) {
          if (out === 'base64') return btoa(binary);
          if (out === 'base64url') return btoa(binary).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
          if (out === 'hex') return Array.from(binary, (c) => c.charCodeAt(0).toString(16).padStart(2, '0')).join('');
          if (out === 'binary' || out === 'latin1') return binary;
          return fromUtf8(binary);
        }
      };
    }
  };
  globalThis.crypto = {
    getRandomValues(array) {
      const view = new Uint8Array(array.buffer, array.byteOffset, array.byteLength);
      const bytes = JSON.parse(host('random', String(view.length)));
      view.set(bytes);
      return array;
    }
  };
  const uuid = () => {
    const b = crypto.getRandomValues(new Uint8Array(16));
    b[6] = (b[6] & 15) | 64;
    b[8] = (b[8] & 63) | 128;
    const h = Array.from(b, (x) => x.toString(16).padStart(2, '0')).join('');
    return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`;
  };
  const nanoid = (size = 21) => {
    const chars = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_-';
    return Array.from(crypto.getRandomValues(new Uint8Array(size)), (b) => chars[b & 63]).join('');
  };
  const sleep = (ms) => {
    host('sleep', String(Math.max(0, Number(ms) || 0)));
    return Promise.resolve();
  };
  globalThis.setTimeout = (fn, ms, ...args) => {
    const run = Promise.resolve().then(() => {
      sleep(ms);
      fn(...args);
    });
    pending.push(run.catch((e) => errors.push(describe(e))));
    return 0;
  };

  // ---- modules -----------------------------------------------------------
  const cache = {};
  const builtins = {
    uuid: () => ({ v4: uuid }),
    nanoid: () => ({ nanoid }),
    atob: () => atob,
    btoa: () => btoa,
    axios: () => axios
  };
  const requireFrom = (folder) => (name) => {
    const local = name.startsWith('.') || name.startsWith('/');
    const key = local ? folder + '\n' + name : name;
    if (has(cache, key)) return cache[key].exports;
    if (builtins[name]) return builtins[name]();
    const found = JSON.parse(host('module', JSON.stringify({ name, folder })));
    const module = { exports: {} };
    cache[key] = module;
    if (name.endsWith('.json')) module.exports = JSON.parse(found.source);
    else {
      const run = new Function('module', 'exports', 'require', found.source);
      run.call(module.exports, module, module.exports, requireFrom(found.folder));
    }
    return module.exports;
  };
  const require = requireFrom('');
  globalThis.require = require;

  // ---- chai --------------------------------------------------------------
  let chai;
  const loadChai = () => {
    if (chai) return chai;
    chai = require('chai');
    chai.use((c, utils) => {
      c.Assertion.addProperty('json', function () {
        const o = this._obj;
        const ok = typeof o === 'object' && o !== null &&
          (Array.isArray(o) || Object.prototype.toString.call(o) === '[object Object]');
        this.assert(ok, 'expected #{this} to be JSON', 'expected #{this} not to be JSON');
      });
      c.Assertion.addMethod('jsonBody', function (...args) {
        const o = this._obj;
        if (args.length === 0) {
          this.assert(typeof o === 'object' && o !== null, 'expected a JSON body', 'expected no JSON body');
        } else if (args.length === 1 && typeof args[0] === 'object') {
          this.assert(utils.eql(o, args[0]), 'expected bodies to be equal', 'expected bodies to differ');
        } else {
          const missing = {};
          const value = get(o, String(args[0]), missing);
          const ok = value !== missing && (args.length === 1 || utils.eql(value, args[1]));
          this.assert(ok, `expected body to match '${args[0]}'`, `expected body not to match '${args[0]}'`);
        }
      });
      c.Assertion.addMethod('jsonSchema', function () {
        throw new Error('jsonSchema is not supported by Brusso yet');
      });
    });
    return chai;
  };
  for (const [name, pick] of [['chai', (c) => c], ['expect', (c) => c.expect], ['assert', (c) => c.assert]]) {
    Object.defineProperty(globalThis, name, { configurable: true, get: () => pick(loadChai()) });
  }

  // `a.b[0]["c d"]`
  const get = (object, path, fallback) => {
    const keys = [];
    String(path).replace(/\[\s*(["'])(.*?)\1\s*\]|\[\s*([^\]]*?)\s*\]|([^.[\]]+)/g,
      (m, q, quoted, plain, dot) => keys.push(quoted ?? plain ?? dot));
    let current = object;
    for (const key of keys) {
      if (current === null || current === undefined || !has(Object(current), key)) return fallback;
      current = current[key];
    }
    return current;
  };

  // ---- variables ---------------------------------------------------------
  const merged = () => Object.assign({}, scopes.global, scopes.collection, scopes.env, scopes.folder,
    scopes.request, scopes.runtime, scopes.data);
  const interpolate = (input) => {
    if (!input) return input;
    const object = typeof input === 'object';
    const all = merged();
    let text = object ? JSON.stringify(input) : String(input);
    for (let depth = 0; depth < 4; depth++) {
      const next = text.replace(/\{\{\s*([^{}]+?)\s*\}\}/g, (match, name) => {
        let value;
        if (name.startsWith('process.env.')) value = scopes.processEnv[name.slice(12)];
        else if (has(all, name)) value = all[name];
        if (value === undefined) return match;
        const string = typeof value === 'string' ? value : JSON.stringify(value);
        return object ? JSON.stringify(string).slice(1, -1) : string;
      });
      if (next === text) break;
      text = next;
    }
    return object ? JSON.parse(text) : text;
  };

  const named = (key) => {
    if (!key) throw new Error('A variable needs a name');
    if (!/^[\w\-.]*$/.test(key)) throw new Error(`Variable name "${key}" contains invalid characters`);
  };
  const access = (scope) => ({
    get: (key) => clone(scopes[scope][key]),
    set: (key, value) => {
      named(key);
      if (value === undefined) delete scopes[scope][key];
      else scopes[scope][key] = clone(value);
    },
    has: (key) => has(scopes[scope], key),
    del: (key) => delete scopes[scope][key],
    all: () => clone(scopes[scope]),
    clear: () => Object.keys(scopes[scope]).forEach((k) => delete scopes[scope][k])
  });
  const env = access('env');
  const runtime = access('runtime');
  const collection = access('collection');
  const global = access('global');

  const cookieList = () => (state.cookies || '').split(';').map((c) => c.trim()).filter(Boolean).map((c) => {
    const at = c.indexOf('=');
    return { key: c.slice(0, at), value: c.slice(at + 1) };
  });

  const sendRequest = async (options, callback) => {
    const config = typeof options === 'string' ? { url: options } : Object.assign({}, options);
    let response;
    let failure;
    try {
      let body = config.data !== undefined ? config.data : config.body;
      const headers = Object.assign({}, config.headers);
      const type = Object.keys(headers).find((h) => h.toLowerCase() === 'content-type');
      if (body !== undefined && body !== null && typeof body !== 'string') {
        if (type && String(headers[type]).includes('x-www-form-urlencoded')) {
          body = Object.entries(body).map(([k, v]) => `${encodeURIComponent(k)}=${encodeURIComponent(v)}`).join('&');
        } else {
          body = JSON.stringify(body);
          if (!type) headers['content-type'] = 'application/json';
        }
      }
      const reply = JSON.parse(host('send', JSON.stringify({
        method: String(config.method || 'GET').toUpperCase(),
        url: interpolate(String(config.url || '')),
        headers: Object.entries(headers).map(([k, v]) => [k, String(v)]),
        body: body === undefined || body === null ? null : body,
        timeout: config.timeout || null
      })));
      response = Object.assign(reply, { data: parseJson(reply.body) });
      delete response.body;
      if (!(response.status >= 200 && response.status < 300) && typeof config.validateStatus !== 'function') {
        failure = new Error(`Request failed with status code ${response.status}`);
        failure.response = response;
        failure.status = response.status;
      }
    } catch (e) {
      failure = e;
    }
    if (typeof callback === 'function') {
      await callback(failure ? failure : null, failure ? failure.response : response);
      return failure ? failure.response : response;
    }
    if (failure) throw failure;
    return response;
  };
  const axios = (config, extra) => sendRequest(typeof config === 'string' ? Object.assign({ url: config }, extra) : config);
  for (const method of ['get', 'delete', 'head', 'options']) {
    axios[method] = (url, config) => sendRequest(Object.assign({}, config, { url, method }));
  }
  for (const method of ['post', 'put', 'patch']) {
    axios[method] = (url, data, config) => sendRequest(Object.assign({}, config, { url, method, data }));
  }

  const summary = (list) => ({
    total: list.length,
    passed: list.filter((r) => r.status === 'pass').length,
    failed: list.filter((r) => r.status === 'fail').length,
    skipped: 0
  });

  const setNext = (name) => {
    flow.nextSet = true;
    flow.next = name === null || name === undefined ? null : String(name);
  };

  const bru = {
    interpolate,
    cwd: () => state.collectionPath,
    getEnvName: () => state.envName || undefined,
    getCollectionName: () => state.collectionName,
    getProcessEnv: (key) => scopes.processEnv[key],
    getEnvVar: env.get,
    setEnvVar: env.set,
    hasEnvVar: env.has,
    deleteEnvVar: env.del,
    getAllEnvVars: env.all,
    deleteAllEnvVars: env.clear,
    getSecretVar: env.get,
    getVar: runtime.get,
    setVar: runtime.set,
    hasVar: runtime.has,
    deleteVar: runtime.del,
    getAllVars: runtime.all,
    deleteAllVars: runtime.clear,
    getCollectionVar: collection.get,
    setCollectionVar: collection.set,
    hasCollectionVar: collection.has,
    deleteCollectionVar: collection.del,
    getAllCollectionVars: collection.all,
    deleteAllCollectionVars: collection.clear,
    getGlobalEnvVar: global.get,
    setGlobalEnvVar: global.set,
    hasGlobalEnvVar: global.has,
    deleteGlobalEnvVar: global.del,
    getAllGlobalEnvVars: global.all,
    getFolderVar: (key) => clone(scopes.folder[key]),
    getRequestVar: (key) => clone(scopes.request[key]),
    sleep,
    setNextRequest: setNext,
    runner: {
      setNextRequest: setNext,
      skipRequest: () => { flow.skip = true; },
      stopExecution: () => { flow.stop = true; },
      iterationIndex: state.iterationIndex,
      totalIterations: state.totalIterations || 1,
      iterationData: {
        get: (key) => clone(key === undefined ? scopes.data : scopes.data[key]),
        has: (key) => has(scopes.data, key),
        unset: (key) => { delete scopes.data[key]; },
        stringify: () => JSON.stringify(scopes.data)
      }
    },
    sendRequest,
    runRequest: async (path) => {
      const reply = JSON.parse(host('run', String(path)));
      reply.data = parseJson(reply.body);
      delete reply.body;
      return reply;
    },
    cookies: {
      get: (name) => cookieList().find((c) => c.key === name)?.value,
      has: (name) => cookieList().some((c) => c.key === name),
      all: cookieList
    },
    getTestResults: async () => ({ summary: summary(results), results: clone(results) }),
    getAssertionResults: async () => ({ summary: summary(state.assertions), results: clone(state.assertions) }),
    isSafeMode: () => true,
    utils: {
      minifyJson: (json) => JSON.stringify(typeof json === 'string' ? JSON.parse(json) : json)
    }
  };
  globalThis.bru = bru;

  // ---- req ---------------------------------------------------------------
  const source = state.req;
  const headerObject = {};
  for (const [name, value] of source.headers) headerObject[name] = value;
  const originalHeaders = JSON.stringify(headerObject);
  const headerKey = (name) => Object.keys(req.headers).find((h) => h.toLowerCase() === String(name).toLowerCase());
  const isJsonRequest = () => source.bodyMode === 'json' || String(req.headers[headerKey('content-type')] || '').includes('json');
  const urlParts = () => {
    const url = interpolate(req.url);
    const match = /^(?:[a-z][\w+.-]*:\/\/)?([^/?#]*)([^?#]*)(?:\?([^#]*))?/i.exec(url) || [];
    return { host: match[1] || '', path: match[2] || '/', query: match[3] || '' };
  };
  let body = source.body === null ? undefined : source.body;
  let bodyChanged = false;
  const req = {
    url: source.url,
    method: source.method,
    headers: headerObject,
    name: source.name,
    getUrl: () => req.url,
    setUrl: (url) => { req.url = String(url); },
    getHost: () => urlParts().host,
    getPath: () => urlParts().path.split('/').map((s) => {
      const found = s.startsWith(':') && source.pathParams.find((p) => p.name === s.slice(1));
      return found && found.value ? found.value : s;
    }).join('/'),
    getQueryString: () => urlParts().query,
    getMethod: () => req.method,
    setMethod: (method) => { req.method = String(method).toUpperCase(); },
    getAuthMode: () => source.authMode,
    getName: () => source.name,
    getTags: () => clone(source.tags),
    getPathParams: () => clone(source.pathParams),
    getExecutionMode: () => state.executionMode,
    getHeaders: () => req.headers,
    setHeaders: (headers) => { req.headers = Object.assign({}, headers); },
    getHeader: (name) => req.headers[headerKey(name)],
    setHeader: (name, value) => {
      const old = headerKey(name);
      if (old !== undefined) delete req.headers[old];
      req.headers[name] = value;
    },
    deleteHeader: (name) => {
      const old = headerKey(name);
      if (old !== undefined) delete req.headers[old];
    },
    deleteHeaders: (names) => names.forEach((n) => req.deleteHeader(n)),
    getBody: (options = {}) => {
      if (options.raw || !isJsonRequest() || typeof body !== 'string') return body;
      return parseJson(body);
    },
    setBody: (data, options = {}) => {
      bodyChanged = true;
      body = !options.raw && data !== null && typeof data === 'object' ? JSON.stringify(data, null, 2) : data;
    },
    get body() { return req.getBody(); },
    set body(value) { req.setBody(value); },
    getTimeout: () => req.timeout,
    setTimeout: (ms) => { req.timeout = Number(ms); },
    setMaxRedirects: (n) => { req.maxRedirects = Number(n); },
    timeout: source.timeout,
    maxRedirects: source.maxRedirects,
    disableParsingResponseJson: () => {},
    onFail: () => {}
  };
  globalThis.req = req;

  // ---- res ---------------------------------------------------------------
  let res;
  let responseBody;
  let responseBodyChanged = false;
  if (state.res) {
    const data = state.res;
    responseBody = parseJson(data.body);
    const headers = {};
    for (const [name, value] of data.headers) {
      const key = name.toLowerCase();
      if (key === 'set-cookie') (headers[key] = headers[key] || []).push(value);
      else headers[key] = has(headers, key) ? headers[key] + ', ' + value : value;
    }
    res = (path) => get(res.body, path);
    Object.assign(res, {
      status: data.status,
      statusText: data.statusText,
      headers,
      body: responseBody,
      responseTime: data.responseTime,
      url: data.url,
      getStatus: () => res.status,
      getStatusText: () => res.statusText,
      getHeaders: () => res.headers,
      getHeader: (name) => res.headers[String(name).toLowerCase()],
      getBody: () => res.body,
      setBody: (value) => {
        res.body = value;
        responseBodyChanged = true;
      },
      getResponseTime: () => res.responseTime,
      getUrl: () => res.url,
      getSize: () => {
        const bytes = { body: data.size, headers: data.headers.reduce((n, [k, v]) => n + k.length + v.length + 4, 0) };
        return Object.assign(bytes, { total: bytes.body + bytes.headers });
      }
    });
    globalThis.res = res;
  }

  // ---- tests -------------------------------------------------------------
  const describe = (error) => ({
    name: (error && error.name) || 'Error',
    message: error && error.message !== undefined ? String(error.message) : show(error)
  });
  globalThis.test = (description, callback) => {
    const slot = { description: String(description), status: 'pass', error: null };
    results.push(slot);
    const fail = (e) => {
      slot.status = 'fail';
      slot.error = describe(e).message;
    };
    try {
      const value = callback();
      if (value && typeof value.then === 'function') {
        const done = value.then(() => {}, fail);
        pending.push(done);
        return done;
      }
    } catch (e) {
      fail(e);
    }
    return Promise.resolve();
  };

  // ---- assertions and post-response variables ----------------------------
  const evaluate = (expression) => {
    const scope = Object.assign({}, merged(), scopes.processEnv, { bru, req, res });
    return new Function('__scope', 'with (__scope) { return (\n' + expression + '\n); }')(scope);
  };
  const literal = (text) => {
    if (typeof text !== 'string' || !text.length) return text;
    const t = text.trim();
    if (t === 'true') return true;
    if (t === 'false') return false;
    if (t === 'null') return null;
    if (t === 'undefined') return undefined;
    if ((t.startsWith('"') && t.endsWith('"')) || (t.startsWith("'") && t.endsWith("'"))) return t.slice(1, -1);
    if (!isNaN(t)) {
      const number = Number(t);
      return number > Number.MAX_SAFE_INTEGER ? t : number;
    }
    if (!t.includes('${')) return t;
    return evaluate('`' + t + '`');
  };

  const UNARY = ['isEmpty', 'isNotEmpty', 'isNull', 'isUndefined', 'isDefined', 'isTruthy', 'isFalsy',
    'isJson', 'isNumber', 'isString', 'isBoolean', 'isArray'];
  const BINARY = ['eq', 'neq', 'gt', 'gte', 'lt', 'lte', 'in', 'notIn', 'contains', 'notContains', 'length',
    'matches', 'notMatches', 'startsWith', 'endsWith', 'between'];
  const parseOperator = (text) => {
    const [first, ...rest] = String(text).trim().split(' ');
    if (UNARY.includes(first)) return [first, ''];
    if (BINARY.includes(first)) return [first, rest.join(' ')];
    return ['eq', String(text)];
  };
  const operand = (text, operator) => {
    if (operator === 'in' || operator === 'notIn') {
      if (text.startsWith('[') && text.endsWith(']')) text = text.slice(1, -1);
      return text.split(',').map((v) => literal(interpolate(v.trim())));
    }
    if (operator === 'between') return text.split(',').map((v) => literal(interpolate(v.trim())));
    if (operator === 'matches' || operator === 'notMatches') {
      if (text.startsWith('/') && text.endsWith('/')) text = text.slice(1, -1);
      return interpolate(text);
    }
    return literal(interpolate(text));
  };
  const check = (operator, lhs, rhs) => {
    const expect = loadChai().expect;
    const starts = (end) => {
      const ok = typeof lhs === 'string' && (end ? lhs.endsWith(rhs) : lhs.startsWith(rhs));
      if (!ok) throw new Error(`expected ${show(lhs)} to ${end ? 'end' : 'start'} with ${show(rhs)}`);
    };
    switch (operator) {
      case 'neq': return expect(lhs).to.not.equal(rhs);
      case 'gt': return expect(lhs).to.be.greaterThan(rhs);
      case 'gte': return expect(lhs).to.be.at.least(rhs);
      case 'lt': return expect(lhs).to.be.lessThan(rhs);
      case 'lte': return expect(lhs).to.be.at.most(rhs);
      case 'in': return expect(lhs).to.be.oneOf(rhs);
      case 'notIn': return expect(lhs).to.not.be.oneOf(rhs);
      case 'contains': return expect(lhs).to.include(rhs);
      case 'notContains': return expect(lhs).to.not.include(rhs);
      case 'length': return expect(lhs).to.have.lengthOf(rhs);
      case 'matches': return expect(lhs).to.match(new RegExp(rhs));
      case 'notMatches': return expect(lhs).to.not.match(new RegExp(rhs));
      case 'startsWith': return starts(false);
      case 'endsWith': return starts(true);
      case 'between': return expect(lhs).to.be.within(rhs[0], rhs[1]);
      case 'isEmpty': return expect(lhs).to.be.empty;
      case 'isNotEmpty': return expect(lhs).to.not.be.empty;
      case 'isNull': return expect(lhs).to.be.null;
      case 'isUndefined': return expect(lhs).to.be.undefined;
      case 'isDefined': return expect(lhs).to.not.be.undefined;
      case 'isTruthy': return expect(lhs).to.be.true;
      case 'isFalsy': return expect(lhs).to.be.false;
      case 'isJson': return expect(lhs).to.be.json;
      case 'isNumber': return expect(lhs).to.be.a('number');
      case 'isString': return expect(lhs).to.be.a('string');
      case 'isBoolean': return expect(lhs).to.be.a('boolean');
      case 'isArray': return expect(lhs).to.be.a('array');
      default: return expect(lhs).to.equal(rhs);
    }
  };

  // ---- entry point -------------------------------------------------------
  const output = () => {
    const text = (value) => (typeof value === 'string' ? value : show(value));
    const changedHeaders = JSON.stringify(req.headers) !== originalHeaders;
    return JSON.stringify({
      url: req.url !== source.url ? req.url : null,
      method: req.method !== source.method ? req.method : null,
      headers: changedHeaders
        ? Object.entries(req.headers).filter(([, v]) => v !== undefined && v !== null).map(([k, v]) => [k, text(v)])
        : null,
      body: bodyChanged ? (body === undefined || body === null ? '' : text(body)) : null,
      timeout: req.timeout !== source.timeout ? Math.max(0, Math.trunc(req.timeout) || 0) : null,
      maxRedirects: req.maxRedirects !== source.maxRedirects ? Math.max(0, Math.trunc(req.maxRedirects) || 0) : null,
      responseBody: responseBodyChanged ? text(res.body) : null,
      vars: scopes,
      results,
      logs,
      errors,
      nextSet: flow.nextSet,
      next: flow.next,
      skip: flow.skip,
      stop: flow.stop
    });
  };

  globalThis.__run = async (job) => {
    const AsyncFunction = Object.getPrototypeOf(async function () {}).constructor;
    for (const code of job.scripts) {
      try {
        await new AsyncFunction(code)();
      } catch (e) {
        errors.push(describe(e));
        break;
      }
    }
    for (const variable of job.variables) {
      try {
        scopes.runtime[variable.name] = clone(evaluate(variable.value));
      } catch (e) {
        errors.push({ name: 'Error', message: `vars:post-response "${variable.name}": ${describe(e).message}` });
      }
    }
    for (const assertion of job.assertions) {
      const slot = { description: `${assertion.name}: ${assertion.value}`, status: 'pass', error: null };
      try {
        const [operator, rest] = parseOperator(assertion.value);
        const lhs = evaluate(assertion.name);
        check(operator, lhs, UNARY.includes(operator) ? undefined : operand(rest, operator));
      } catch (e) {
        slot.status = 'fail';
        slot.error = describe(e).message;
      }
      results.push(slot);
    }
    while (pending.length) await Promise.all(pending.splice(0));
    return output();
  };
})();

// `window.bru` of a Bruno App, talking to Brusso over the local server.
(() => {
  const token = __BRUSSO_TOKEN__;
  const initial = __BRUSSO_STATE__;
  const call = async (method, params) => {
    const reply = await fetch('/__brusso/api', {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-brusso-token': token },
      body: JSON.stringify({ method, params: params || {} })
    });
    const answer = await reply.json();
    if (!reply.ok) throw new Error(answer.error || `Brusso answered ${reply.status}`);
    return answer.result;
  };
  const emit = (name, value) => {
    const listener = ctx[name] || (ctx.http && ctx.http[name]);
    if (typeof listener === 'function') {
      try { listener(value); } catch (error) { console.error(error); }
    }
  };
  const dark = window.matchMedia ? window.matchMedia('(prefers-color-scheme: dark)') : null;
  const theme = () => {
    const name = dark && dark.matches ? 'dark' : 'light';
    return { name, mode: name, config: {} };
  };
  const variablesChanged = (next) => {
    if (JSON.stringify(next) === JSON.stringify(ctx.variables.resolved)) return;
    ctx.variables.resolved = next;
    emit('onVariablesChange', ctx.variables);
  };
  const run = async (pathname, options) => {
    const result = await call('run', {
      pathname,
      runtimeVariables: (options && options.runtimeVariables) || {}
    });
    variablesChanged(result.variables);
    return result;
  };

  const ctx = {
    theme: theme(),
    variables: {
      resolved: initial.variables,
      runtime: {
        set: async (name, value) => {
          const result = await call('setVariable', { name: String(name), value });
          variablesChanged(result.variables);
        }
      }
    },
    log: (...args) => {
      console.log(...args);
      const text = args.map((a) => (typeof a === 'string' ? a : JSON.stringify(a))).join(' ');
      call('log', { text }).catch(() => {});
    }
  };

  if (initial.level === 'request') {
    ctx.http = { response: null };
    ctx.assertions = [];
    ctx.tests = [];
    ctx.submitRequest = async (options) => {
      const result = await run(null, options);
      ctx.http.response = result.response;
      ctx.assertions = result.assertions;
      ctx.tests = result.tests;
      emit('onResponseChange', result.response);
      emit('onAssertionsChange', result.assertions);
      emit('onTestsChange', result.tests);
      return result.response;
    };
  } else {
    ctx.collection = initial.collection;
    ctx.listRequests = () => call('listRequests');
    ctx.runRequest = async (pathname, options) => (await run(pathname, options)).response;
  }

  const bru = { ctx };
  window.bru = bru;
  if (dark && dark.addEventListener) {
    dark.addEventListener('change', () => {
      ctx.theme = theme();
      emit('onThemeChange', ctx.theme);
    });
  }
  window.addEventListener('load', () => {
    setTimeout(() => {
      emit('onInit', bru);
      if (ctx.collection) emit('onCollectionChange', ctx.collection);
    }, 0);
  });
})();

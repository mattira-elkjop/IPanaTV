// A thread for the core of a fetched version. It has the same address in every version, and so the same
// database. Never changes, like `starter.js`.
'use strict';
self.onmessage = function (e) {
  self.onmessage = null;
  self.CODE = e.data.code;
  (0, eval)(self.CODE);
};

// What is on the screen before anything is filled in.
'use strict';
document.body.innerHTML = [
  '<div id="lists">',
  '<div id="rail"></div>',
  '<div id="columns">',
  '<div id="beside"><div id="heading"></div><div id="side"></div></div>',
  '<div id="body">',
  '<div id="title"></div>',
  '<input id="search" placeholder="Search channels, movies and series" autocomplete="off">',
  '<div id="about"></div>',
  '<div id="empty"></div>',
  '<div id="list"></div>',
  '<div id="guide"></div>',
  '<div id="purpose"></div>',
  '</div>',
  '</div>',
  '<div id="status"><span id="count"></span><span id="note"></span><span id="state"></span><b id="clock"></b></div>',
  '</div>',
  '<div id="page"></div>',
  '<div id="over"></div>',
  '<div id="hint"></div>',
  '<div id="number"></div>',
].join('\n');

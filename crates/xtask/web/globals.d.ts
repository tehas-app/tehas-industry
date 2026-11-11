// What a page's scripts share through the page's globals, for the type check
// (`cargo xtask web`). kit.js also hands `Kit` to the Node tests through
// `module.exports`, which makes the checker read it as a module: in the
// browser it is a global, as declared here.
declare var Kit: typeof import("../../workshop/assets/kit.js").Kit;

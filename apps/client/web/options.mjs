// Source tests run on Node. The static build emits a plain module for browsers without JSON imports.
import options from "./options.json" with { type: "json" };

export default options;

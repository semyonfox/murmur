import i18next from "eslint-plugin-i18next";
import tsParser from "@typescript-eslint/parser";

export default [
    {
        files: ["src/**/*.{ts,tsx}"],
        languageOptions: {
            parser: tsParser,
            parserOptions: {
                ecmaFeatures: {
                    jsx: true,
                },
            },
        },
        plugins: {
            i18next,
        },
        rules: {
            "i18next/no-literal-string": [
                "error",
                {
                    markupOnly: true,
                    ignoreAttribute: [
                        "className",
                        "style",
                        "type",
                        "id",
                        "name",
                        "key",
                        "data-*",
                        "aria-*",
                    ],
                },
            ],
        },
    },
];

//! Technology detection from what a repository contains.
//!
//! Signals, strongest first:
//!
//! - **detected** (direct evidence): a characteristic file (`Cargo.toml`,
//!   `Dockerfile`, `drizzle.config.ts`), a dependency declared in a
//!   manifest (`react` in `package.json`), a service declared in a compose
//!   file (`image: postgres:16`) or bytes of code in a language;
//! - **inferred** (indirect): a repository topic, a technology named in the
//!   repository description, or a database client library (`pg` suggests
//!   PostgreSQL but does not prove which server).
//!
//! Matching is exact (file names, dependency names, image names), never by
//! substring, and files under vendored, generated or example directories
//! are ignored. The catalog and the rules are plain tables: adding a
//! technology is adding a line.
//!
//! A detection describes a repository, not a skill of its owner.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// What kind of technology it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TechKind {
    Language,
    Runtime,
    Framework,
    Library,
    Database,
    Infrastructure,
    Tool,
    Testing,
}

impl TechKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Language => "language",
            Self::Runtime => "runtime",
            Self::Framework => "framework",
            Self::Library => "library",
            Self::Database => "database",
            Self::Infrastructure => "infrastructure",
            Self::Tool => "tool",
            Self::Testing => "testing",
        }
    }

    /// Group shown in the technology profile.
    pub const fn group(self) -> &'static str {
        match self {
            Self::Language => "Languages",
            Self::Runtime | Self::Framework | Self::Library => "Frameworks & libraries",
            Self::Database => "Databases",
            Self::Infrastructure => "Infrastructure",
            Self::Tool | Self::Testing => "Tools",
        }
    }
}

/// Which part of an application a framework builds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Frontend,
    Backend,
    Other,
}

/// A known technology.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tech {
    /// Stable lowercase id (also what `tech:` searches match).
    pub id: &'static str,
    pub name: &'static str,
    pub kind: TechKind,
    pub side: Side,
    /// Other spellings used as GitHub topics or language names.
    pub aliases: &'static [&'static str],
}

/// How sure the detection is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    /// Direct evidence in the repository.
    Detected,
    /// An indirect signal suggests it.
    Inferred,
}

impl Confidence {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Detected => "detected",
            Self::Inferred => "inferred",
        }
    }
}

/// Why a technology was reported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum Evidence {
    /// A characteristic file exists.
    File { path: String },
    /// A manifest declares the package.
    Dependency { manifest: String, package: String },
    /// A compose file declares a service running this image.
    Service { file: String, image: String },
    /// GitHub counted bytes of code in this language.
    Language { bytes: u64, permille: u32 },
    /// The repository has this topic.
    Topic { topic: String },
    /// The repository description names it.
    Description { term: String },
}

impl Evidence {
    /// One line for the interface.
    pub fn describe(&self) -> String {
        match self {
            Self::File { path } => format!("file {path}"),
            Self::Dependency { manifest, package } => format!("{package} in {manifest}"),
            Self::Service { file, image } => format!("service image {image} in {file}"),
            Self::Language { bytes, permille } => format!(
                "{}.{}% of the code ({} KB)",
                permille / 10,
                permille % 10,
                bytes.div_ceil(1024)
            ),
            Self::Topic { topic } => format!("topic {topic}"),
            Self::Description { term } => format!("\"{term}\" in the description"),
        }
    }

    const fn confidence(&self) -> Confidence {
        match self {
            Self::Topic { .. } | Self::Description { .. } => Confidence::Inferred,
            _ => Confidence::Detected,
        }
    }
}

/// A technology found in one repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detection {
    pub id: String,
    pub name: String,
    pub kind: TechKind,
    pub confidence: Confidence,
    /// At most [`MAX_EVIDENCE`] items, strongest first.
    pub evidence: Vec<Evidence>,
}

impl Detection {
    pub fn side(&self) -> Side {
        lookup(&self.id).map_or(Side::Other, |t| t.side)
    }
}

pub const MAX_EVIDENCE: usize = 3;

/// Files deeper than this (`a/b/c/d/file` is 5) are not considered.
pub const MAX_DEPTH: usize = 4;

/// Manifests downloaded per repository, shallowest first.
pub const MAX_MANIFESTS: usize = 8;

/// Larger manifests are skipped rather than parsed.
pub const MAX_MANIFEST_BYTES: usize = 512 * 1024;

/// Languages below this share of a repository's code are not reported
/// (a stray script should not put Shell in the profile).
pub const MIN_LANGUAGE_PERMILLE: u32 = 10;

const fn tech(id: &'static str, name: &'static str, kind: TechKind) -> Tech {
    Tech {
        id,
        name,
        kind,
        side: Side::Other,
        aliases: &[],
    }
}

const fn with_side(mut t: Tech, side: Side) -> Tech {
    t.side = side;
    t
}

const fn with_aliases(mut t: Tech, aliases: &'static [&'static str]) -> Tech {
    t.aliases = aliases;
    t
}

use Side::{Backend, Frontend};
use TechKind::{Database, Framework, Infrastructure, Language, Library, Runtime, Testing, Tool};

const fn fe(id: &'static str, name: &'static str) -> Tech {
    with_side(tech(id, name, Framework), Frontend)
}

const fn be(id: &'static str, name: &'static str) -> Tech {
    with_side(tech(id, name, Framework), Backend)
}

/// Every technology SENTRI can report besides plain language names.
pub const CATALOG: &[Tech] = &[
    // Languages (GitHub's names are matched case-insensitively).
    with_aliases(tech("rust", "Rust", Language), &["rust-lang"]),
    tech("javascript", "JavaScript", Language),
    with_aliases(tech("typescript", "TypeScript", Language), &["ts"]),
    with_aliases(tech("python", "Python", Language), &["python3"]),
    with_aliases(tech("go", "Go", Language), &["golang"]),
    tech("php", "PHP", Language),
    tech("ruby", "Ruby", Language),
    tech("java", "Java", Language),
    tech("kotlin", "Kotlin", Language),
    tech("c", "C", Language),
    with_aliases(tech("cpp", "C++", Language), &["c++"]),
    with_aliases(tech("csharp", "C#", Language), &["c#"]),
    tech("dart", "Dart", Language),
    tech("swift", "Swift", Language),
    tech("elixir", "Elixir", Language),
    tech("lua", "Lua", Language),
    with_aliases(tech("shell", "Shell", Language), &["bash"]),
    tech("html", "HTML", Language),
    with_aliases(tech("css", "CSS", Language), &["scss"]),
    // Runtimes and package managers.
    with_aliases(tech("nodejs", "Node.js", Runtime), &["node", "node-js"]),
    tech("bun", "Bun", Runtime),
    tech("deno", "Deno", Runtime),
    tech("dotnet", ".NET", Runtime),
    tech("npm", "npm", Tool),
    tech("pnpm", "pnpm", Tool),
    tech("yarn", "Yarn", Tool),
    tech("poetry", "Poetry", Tool),
    tech("uv", "uv", Tool),
    tech("pipenv", "Pipenv", Tool),
    tech("composer", "Composer", Tool),
    tech("maven", "Maven", Tool),
    tech("gradle", "Gradle", Tool),
    // Frontend frameworks.
    with_aliases(fe("react", "React"), &["reactjs", "react-js"]),
    with_aliases(fe("nextjs", "Next.js"), &["next", "next-js"]),
    with_aliases(fe("vue", "Vue"), &["vuejs", "vue3"]),
    with_aliases(fe("nuxt", "Nuxt"), &["nuxtjs"]),
    fe("svelte", "Svelte"),
    fe("sveltekit", "SvelteKit"),
    fe("angular", "Angular"),
    fe("astro", "Astro"),
    with_aliases(fe("solid", "Solid"), &["solidjs"]),
    fe("preact", "Preact"),
    fe("remix", "Remix"),
    with_aliases(fe("react-native", "React Native"), &["reactnative"]),
    fe("expo", "Expo"),
    fe("flutter", "Flutter"),
    // Backend frameworks.
    with_aliases(be("express", "Express"), &["expressjs"]),
    be("fastify", "Fastify"),
    be("nestjs", "NestJS"),
    be("hono", "Hono"),
    be("elysia", "Elysia"),
    be("koa", "Koa"),
    be("axum", "Axum"),
    be("actix-web", "Actix Web"),
    be("rocket", "Rocket"),
    be("warp", "warp"),
    be("django", "Django"),
    be("flask", "Flask"),
    be("fastapi", "FastAPI"),
    be("gin", "Gin"),
    be("echo", "Echo"),
    be("fiber", "Fiber"),
    be("chi", "chi"),
    be("laravel", "Laravel"),
    be("symfony", "Symfony"),
    be("slim", "Slim"),
    with_aliases(be("rails", "Ruby on Rails"), &["ruby-on-rails"]),
    be("sinatra", "Sinatra"),
    // Desktop, terminal and game frameworks.
    tech("tauri", "Tauri", Framework),
    tech("electron", "Electron", Framework),
    tech("ratatui", "Ratatui", Framework),
    tech("bubbletea", "Bubble Tea", Framework),
    tech("bevy", "Bevy", Framework),
    tech("leptos", "Leptos", Framework),
    tech("yew", "Yew", Framework),
    tech("dioxus", "Dioxus", Framework),
    tech("egui", "egui", Framework),
    tech("iced", "iced", Framework),
    tech("gtk", "GTK", Framework),
    // Libraries.
    tech("tokio", "Tokio", Library),
    tech("reqwest", "reqwest", Library),
    tech("clap", "clap", Library),
    with_aliases(tech("tailwind", "Tailwind CSS", Library), &["tailwindcss"]),
    tech("bootstrap", "Bootstrap", Library),
    tech("mui", "Material UI", Library),
    tech("redux", "Redux", Library),
    tech("tanstack-query", "TanStack Query", Library),
    with_aliases(tech("threejs", "three.js", Library), &["three-js"]),
    tech("d3", "D3", Library),
    tech("jquery", "jQuery", Library),
    tech("graphql", "GraphQL", Library),
    tech("apollo", "Apollo", Library),
    tech("trpc", "tRPC", Library),
    tech("zod", "Zod", Library),
    with_aliases(tech("socketio", "Socket.IO", Library), &["socket-io"]),
    tech("grpc", "gRPC", Library),
    tech("webassembly", "WebAssembly", Library),
    tech("cobra", "Cobra", Library),
    tech("pydantic", "Pydantic", Library),
    tech("celery", "Celery", Library),
    tech("streamlit", "Streamlit", Framework),
    tech("numpy", "NumPy", Library),
    tech("pandas", "pandas", Library),
    tech("polars", "Polars", Library),
    tech("matplotlib", "Matplotlib", Library),
    with_aliases(tech("pytorch", "PyTorch", Library), &["torch"]),
    tech("tensorflow", "TensorFlow", Library),
    with_aliases(tech("scikit-learn", "scikit-learn", Library), &["sklearn"]),
    tech("transformers", "Transformers", Library),
    tech("langchain", "LangChain", Library),
    tech("opencv", "OpenCV", Library),
    with_aliases(tech("jupyter", "Jupyter", Tool), &["jupyter notebook"]),
    tech("scrapy", "Scrapy", Framework),
    tech("selenium", "Selenium", Testing),
    tech("sidekiq", "Sidekiq", Library),
    tech("livewire", "Livewire", Library),
    // ORMs and data access.
    with_aliases(tech("drizzle", "Drizzle ORM", Library), &["drizzle-orm"]),
    tech("prisma", "Prisma", Library),
    tech("typeorm", "TypeORM", Library),
    tech("sequelize", "Sequelize", Library),
    tech("mongoose", "Mongoose", Library),
    tech("sqlx", "SQLx", Library),
    tech("diesel", "Diesel", Library),
    tech("sea-orm", "SeaORM", Library),
    tech("sqlalchemy", "SQLAlchemy", Library),
    tech("gorm", "GORM", Library),
    tech("doctrine", "Doctrine", Library),
    // Databases and data services.
    with_aliases(tech("postgresql", "PostgreSQL", Database), &["postgres"]),
    tech("mysql", "MySQL", Database),
    tech("mariadb", "MariaDB", Database),
    tech("sqlite", "SQLite", Database),
    with_aliases(tech("mongodb", "MongoDB", Database), &["mongo"]),
    tech("redis", "Redis", Database),
    tech("elasticsearch", "Elasticsearch", Database),
    tech("clickhouse", "ClickHouse", Database),
    tech("memcached", "Memcached", Database),
    tech("rabbitmq", "RabbitMQ", Infrastructure),
    tech("kafka", "Kafka", Infrastructure),
    tech("minio", "MinIO", Infrastructure),
    tech("supabase", "Supabase", Database),
    tech("firebase", "Firebase", Database),
    // Infrastructure and delivery.
    with_aliases(tech("docker", "Docker", Infrastructure), &["dockerfile"]),
    tech("docker-compose", "Docker Compose", Infrastructure),
    with_aliases(tech("kubernetes", "Kubernetes", Infrastructure), &["k8s"]),
    tech("helm", "Helm", Infrastructure),
    tech("terraform", "Terraform", Infrastructure),
    tech("ansible", "Ansible", Infrastructure),
    tech("vagrant", "Vagrant", Infrastructure),
    tech("nginx", "nginx", Infrastructure),
    tech("nix", "Nix", Infrastructure),
    tech("github-actions", "GitHub Actions", Infrastructure),
    tech("gitlab-ci", "GitLab CI", Infrastructure),
    tech("vercel", "Vercel", Infrastructure),
    tech("netlify", "Netlify", Infrastructure),
    tech("flyio", "Fly.io", Infrastructure),
    tech("cloudflare-workers", "Cloudflare Workers", Infrastructure),
    tech("aws", "AWS", Infrastructure),
    with_aliases(
        tech("gcp", "Google Cloud", Infrastructure),
        &["google-cloud"],
    ),
    // Build tools and quality.
    tech("vite", "Vite", Tool),
    tech("webpack", "webpack", Tool),
    tech("turborepo", "Turborepo", Tool),
    tech("nx", "Nx", Tool),
    tech("lerna", "Lerna", Tool),
    tech("cmake", "CMake", Tool),
    with_aliases(tech("make", "Make", Tool), &["makefile"]),
    tech("meson", "Meson", Tool),
    tech("just", "just", Tool),
    tech("eslint", "ESLint", Tool),
    tech("prettier", "Prettier", Tool),
    tech("biome", "Biome", Tool),
    tech("jest", "Jest", Testing),
    tech("vitest", "Vitest", Testing),
    tech("playwright", "Playwright", Testing),
    tech("cypress", "Cypress", Testing),
    tech("pytest", "pytest", Testing),
    tech("phpunit", "PHPUnit", Testing),
    tech("rspec", "RSpec", Testing),
];

/// Names too common as ordinary words to be read as a technology in free
/// text ("express your interest", "go to", "Spring 2027", "the C level").
/// They still count in files, manifests, languages and topics.
pub const AMBIGUOUS_TERMS: &[&str] = &[
    "c",
    "r",
    "d",
    "go",
    "ts",
    "uv",
    "bun",
    "yarn",
    "poetry",
    "composer",
    "next",
    "solid",
    "remix",
    "expo",
    "express",
    "rocket",
    "warp",
    "gin",
    "echo",
    "fiber",
    "chi",
    "slim",
    "electron",
    "clap",
    "iced",
    "bootstrap",
    "apollo",
    "cobra",
    "celery",
    "transformers",
    "drizzle",
    "diesel",
    "doctrine",
    "helm",
    "nix",
    "make",
    "just",
    "biome",
    "jest",
    "nx",
    "swift",
    "shell",
    "dart",
    "rails",
    "sinatra",
    "koa",
    "astro",
    "node",
    "torch",
    "warp",
    "mui",
    "chi",
    "hono",
    "elysia",
    "meson",
    "vagrant",
    "egui",
    "yew",
    "leptos",
    "redux",
];

/// Spellings of a technology that are safe to look for in free text
/// (descriptions, opportunity texts), lowercase: id, name and aliases
/// without [`AMBIGUOUS_TERMS`].
pub fn text_terms(t: &Tech) -> Vec<String> {
    let mut terms: Vec<String> = std::iter::once(t.id)
        .chain(std::iter::once(t.name))
        .chain(t.aliases.iter().copied())
        .map(str::to_lowercase)
        .filter(|term| term.len() > 1 && !AMBIGUOUS_TERMS.contains(&term.as_str()))
        .collect();
    terms.sort();
    terms.dedup();
    terms
}

/// Technologies a repository description names, as inferred detections
/// (a description says what a project is about, not what it is built with).
pub fn from_description(description: &str) -> Vec<Detection> {
    let text = description.to_lowercase();
    let mut out = Vec::new();
    for t in CATALOG {
        let Some(term) = text_terms(t)
            .into_iter()
            .find(|term| crate::profile::contains_term(&text, term))
        else {
            continue;
        };
        out.push(Detection {
            id: t.id.to_owned(),
            name: t.name.to_owned(),
            kind: t.kind,
            confidence: Confidence::Inferred,
            evidence: vec![Evidence::Description { term }],
        });
    }
    out
}

/// The catalog entry for an id, alias or language name.
pub fn lookup(name: &str) -> Option<&'static Tech> {
    let key = name.trim().to_ascii_lowercase();
    CATALOG
        .iter()
        .find(|t| t.id == key || t.name.eq_ignore_ascii_case(&key) || t.aliases.contains(&&*key))
}

/// How a file rule matches a path.
#[derive(Debug, Clone, Copy)]
enum Pat {
    /// The file name, exactly.
    Name(&'static str),
    /// The file name starts with this (`drizzle.config.` matches `.ts`, `.js`…).
    Prefix(&'static str),
    /// The file name ends with this.
    Suffix(&'static str),
    /// A YAML file directly in this directory.
    YamlIn(&'static str),
}

impl Pat {
    fn matches(self, path: &str, file: &str) -> bool {
        match self {
            Self::Name(name) => file == name,
            Self::Prefix(prefix) => file.len() > prefix.len() && file.starts_with(prefix),
            Self::Suffix(suffix) => file.len() > suffix.len() && file.ends_with(suffix),
            Self::YamlIn(dir) => {
                path.strip_prefix(dir)
                    .is_some_and(|rest| !rest.contains('/'))
                    && std::path::Path::new(file).extension().is_some_and(|e| {
                        e.eq_ignore_ascii_case("yml") || e.eq_ignore_ascii_case("yaml")
                    })
            }
        }
    }
}

/// Characteristic files. All of them are direct evidence.
const FILE_RULES: &[(Pat, &str)] = &[
    (Pat::Name("Cargo.toml"), "rust"),
    (Pat::Name("package.json"), "nodejs"),
    (Pat::Name(".nvmrc"), "nodejs"),
    (Pat::Name("bun.lock"), "bun"),
    (Pat::Name("bun.lockb"), "bun"),
    (Pat::Name("bunfig.toml"), "bun"),
    (Pat::Name("deno.json"), "deno"),
    (Pat::Name("deno.jsonc"), "deno"),
    (Pat::Name("deno.lock"), "deno"),
    (Pat::Name("package-lock.json"), "npm"),
    (Pat::Name("pnpm-lock.yaml"), "pnpm"),
    (Pat::Name("pnpm-workspace.yaml"), "pnpm"),
    (Pat::Name("yarn.lock"), "yarn"),
    (Pat::Name("tsconfig.json"), "typescript"),
    (Pat::Name("pyproject.toml"), "python"),
    (Pat::Name("requirements.txt"), "python"),
    (Pat::Name("setup.py"), "python"),
    (Pat::Name("Pipfile"), "pipenv"),
    (Pat::Name("poetry.lock"), "poetry"),
    (Pat::Name("uv.lock"), "uv"),
    (Pat::Name("go.mod"), "go"),
    (Pat::Name("composer.json"), "php"),
    (Pat::Name("composer.json"), "composer"),
    (Pat::Name("Gemfile"), "ruby"),
    (Pat::Name("pom.xml"), "maven"),
    (Pat::Name("build.gradle"), "gradle"),
    (Pat::Name("build.gradle.kts"), "gradle"),
    (Pat::Suffix(".csproj"), "dotnet"),
    (Pat::Suffix(".fsproj"), "dotnet"),
    (Pat::Name("mix.exs"), "elixir"),
    (Pat::Name("pubspec.yaml"), "dart"),
    (Pat::Name("Package.swift"), "swift"),
    (Pat::Name("CMakeLists.txt"), "cmake"),
    (Pat::Name("Makefile"), "make"),
    (Pat::Name("meson.build"), "meson"),
    (Pat::Name("justfile"), "just"),
    (Pat::Name("Justfile"), "just"),
    (Pat::Name("flake.nix"), "nix"),
    (Pat::Name("shell.nix"), "nix"),
    (Pat::Name("Dockerfile"), "docker"),
    (Pat::Prefix("Dockerfile."), "docker"),
    (Pat::Suffix(".Dockerfile"), "docker"),
    (Pat::Suffix(".dockerfile"), "docker"),
    (Pat::Name("docker-compose.yml"), "docker-compose"),
    (Pat::Name("docker-compose.yaml"), "docker-compose"),
    (Pat::Name("compose.yml"), "docker-compose"),
    (Pat::Name("compose.yaml"), "docker-compose"),
    (Pat::Name("kustomization.yaml"), "kubernetes"),
    (Pat::Name("Chart.yaml"), "helm"),
    (Pat::Suffix(".tf"), "terraform"),
    (Pat::Name("ansible.cfg"), "ansible"),
    (Pat::Name("Vagrantfile"), "vagrant"),
    (Pat::YamlIn(".github/workflows/"), "github-actions"),
    (Pat::Name(".gitlab-ci.yml"), "gitlab-ci"),
    (Pat::Name("vercel.json"), "vercel"),
    (Pat::Name("netlify.toml"), "netlify"),
    (Pat::Name("fly.toml"), "flyio"),
    (Pat::Name("wrangler.toml"), "cloudflare-workers"),
    (Pat::Name("wrangler.json"), "cloudflare-workers"),
    (Pat::Name("wrangler.jsonc"), "cloudflare-workers"),
    (Pat::Prefix("drizzle.config."), "drizzle"),
    (Pat::Suffix(".prisma"), "prisma"),
    (Pat::Prefix("next.config."), "nextjs"),
    (Pat::Prefix("nuxt.config."), "nuxt"),
    (Pat::Prefix("vite.config."), "vite"),
    (Pat::Prefix("svelte.config."), "svelte"),
    (Pat::Prefix("astro.config."), "astro"),
    (Pat::Prefix("remix.config."), "remix"),
    (Pat::Name("angular.json"), "angular"),
    (Pat::Prefix("tailwind.config."), "tailwind"),
    (Pat::Prefix("webpack.config."), "webpack"),
    (Pat::Name("tauri.conf.json"), "tauri"),
    (Pat::Name("turbo.json"), "turborepo"),
    (Pat::Name("nx.json"), "nx"),
    (Pat::Name("lerna.json"), "lerna"),
    (Pat::Prefix("jest.config."), "jest"),
    (Pat::Prefix("vitest.config."), "vitest"),
    (Pat::Prefix("playwright.config."), "playwright"),
    (Pat::Prefix("cypress.config."), "cypress"),
    (Pat::Name("pytest.ini"), "pytest"),
    (Pat::Name("phpunit.xml"), "phpunit"),
    (Pat::Name("phpunit.xml.dist"), "phpunit"),
    (Pat::Name(".rspec"), "rspec"),
    (Pat::Prefix("eslint.config."), "eslint"),
    (Pat::Prefix(".eslintrc"), "eslint"),
    (Pat::Prefix(".prettierrc"), "prettier"),
    (Pat::Name("biome.json"), "biome"),
    (Pat::Name("biome.jsonc"), "biome"),
];

/// Package ecosystems with a manifest SENTRI reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Eco {
    Npm,
    Cargo,
    PyPI,
    Go,
    Composer,
    Gems,
}

/// How a dependency rule matches a package name.
#[derive(Debug, Clone, Copy)]
enum Dep {
    Is(&'static str),
    /// Prefix up to a path or scope boundary (`github.com/labstack/echo`
    /// matches `/v4`, `@aws-sdk/` any package of the scope).
    Under(&'static str),
}

impl Dep {
    fn matches(self, package: &str) -> bool {
        match self {
            Self::Is(name) => package == name,
            Self::Under(prefix) => {
                package == prefix.trim_end_matches('/')
                    || package
                        .strip_prefix(prefix)
                        .is_some_and(|rest| prefix.ends_with('/') || rest.starts_with('/'))
            }
        }
    }
}

const D: Confidence = Confidence::Detected;
/// A client library: the project talks to the service, but which server
/// it runs (or whether it is only optional) is not proven.
const I: Confidence = Confidence::Inferred;

/// Declared dependencies. Names are exact (npm and Cargo are case
/// sensitive; `PyPI` names are compared normalized).
const DEP_RULES: &[(Eco, Dep, &str, Confidence)] = &[
    (Eco::Npm, Dep::Is("react"), "react", D),
    (Eco::Npm, Dep::Is("react-dom"), "react", D),
    (Eco::Npm, Dep::Is("next"), "nextjs", D),
    (Eco::Npm, Dep::Is("vue"), "vue", D),
    (Eco::Npm, Dep::Is("nuxt"), "nuxt", D),
    (Eco::Npm, Dep::Is("svelte"), "svelte", D),
    (Eco::Npm, Dep::Is("@sveltejs/kit"), "sveltekit", D),
    (Eco::Npm, Dep::Is("@angular/core"), "angular", D),
    (Eco::Npm, Dep::Is("astro"), "astro", D),
    (Eco::Npm, Dep::Is("solid-js"), "solid", D),
    (Eco::Npm, Dep::Is("preact"), "preact", D),
    (Eco::Npm, Dep::Under("@remix-run/"), "remix", D),
    (Eco::Npm, Dep::Is("react-native"), "react-native", D),
    (Eco::Npm, Dep::Is("expo"), "expo", D),
    (Eco::Npm, Dep::Is("express"), "express", D),
    (Eco::Npm, Dep::Is("fastify"), "fastify", D),
    (Eco::Npm, Dep::Is("@nestjs/core"), "nestjs", D),
    (Eco::Npm, Dep::Is("hono"), "hono", D),
    (Eco::Npm, Dep::Is("elysia"), "elysia", D),
    (Eco::Npm, Dep::Is("koa"), "koa", D),
    (Eco::Npm, Dep::Is("electron"), "electron", D),
    (Eco::Npm, Dep::Is("@tauri-apps/api"), "tauri", D),
    (Eco::Npm, Dep::Is("typescript"), "typescript", D),
    (Eco::Npm, Dep::Is("tailwindcss"), "tailwind", D),
    (Eco::Npm, Dep::Is("bootstrap"), "bootstrap", D),
    (Eco::Npm, Dep::Is("@mui/material"), "mui", D),
    (Eco::Npm, Dep::Is("redux"), "redux", D),
    (Eco::Npm, Dep::Is("@reduxjs/toolkit"), "redux", D),
    (Eco::Npm, Dep::Under("@tanstack/"), "tanstack-query", D),
    (Eco::Npm, Dep::Is("three"), "threejs", D),
    (Eco::Npm, Dep::Is("d3"), "d3", D),
    (Eco::Npm, Dep::Is("jquery"), "jquery", D),
    (Eco::Npm, Dep::Is("graphql"), "graphql", D),
    (Eco::Npm, Dep::Under("@apollo/"), "apollo", D),
    (Eco::Npm, Dep::Under("@trpc/"), "trpc", D),
    (Eco::Npm, Dep::Is("zod"), "zod", D),
    (Eco::Npm, Dep::Is("socket.io"), "socketio", D),
    (Eco::Npm, Dep::Is("socket.io-client"), "socketio", D),
    (Eco::Npm, Dep::Is("drizzle-orm"), "drizzle", D),
    (Eco::Npm, Dep::Is("drizzle-kit"), "drizzle", D),
    (Eco::Npm, Dep::Is("prisma"), "prisma", D),
    (Eco::Npm, Dep::Is("@prisma/client"), "prisma", D),
    (Eco::Npm, Dep::Is("typeorm"), "typeorm", D),
    (Eco::Npm, Dep::Is("sequelize"), "sequelize", D),
    (Eco::Npm, Dep::Is("mongoose"), "mongoose", D),
    (Eco::Npm, Dep::Is("mongoose"), "mongodb", I),
    (Eco::Npm, Dep::Is("mongodb"), "mongodb", I),
    (Eco::Npm, Dep::Is("pg"), "postgresql", I),
    (Eco::Npm, Dep::Is("postgres"), "postgresql", I),
    (Eco::Npm, Dep::Is("mysql"), "mysql", I),
    (Eco::Npm, Dep::Is("mysql2"), "mysql", I),
    (Eco::Npm, Dep::Is("redis"), "redis", I),
    (Eco::Npm, Dep::Is("ioredis"), "redis", I),
    (Eco::Npm, Dep::Is("better-sqlite3"), "sqlite", I),
    (Eco::Npm, Dep::Is("@supabase/supabase-js"), "supabase", D),
    (Eco::Npm, Dep::Is("firebase"), "firebase", D),
    (Eco::Npm, Dep::Under("@aws-sdk/"), "aws", I),
    (Eco::Npm, Dep::Under("@google-cloud/"), "gcp", I),
    (Eco::Npm, Dep::Is("vite"), "vite", D),
    (Eco::Npm, Dep::Is("webpack"), "webpack", D),
    (Eco::Npm, Dep::Is("jest"), "jest", D),
    (Eco::Npm, Dep::Is("vitest"), "vitest", D),
    (Eco::Npm, Dep::Is("@playwright/test"), "playwright", D),
    (Eco::Npm, Dep::Is("cypress"), "cypress", D),
    (Eco::Npm, Dep::Is("eslint"), "eslint", D),
    (Eco::Npm, Dep::Is("prettier"), "prettier", D),
    (Eco::Npm, Dep::Is("@biomejs/biome"), "biome", D),
    (Eco::Cargo, Dep::Is("tokio"), "tokio", D),
    (Eco::Cargo, Dep::Is("axum"), "axum", D),
    (Eco::Cargo, Dep::Is("actix-web"), "actix-web", D),
    (Eco::Cargo, Dep::Is("rocket"), "rocket", D),
    (Eco::Cargo, Dep::Is("warp"), "warp", D),
    (Eco::Cargo, Dep::Is("ratatui"), "ratatui", D),
    (Eco::Cargo, Dep::Is("tauri"), "tauri", D),
    (Eco::Cargo, Dep::Is("bevy"), "bevy", D),
    (Eco::Cargo, Dep::Is("leptos"), "leptos", D),
    (Eco::Cargo, Dep::Is("yew"), "yew", D),
    (Eco::Cargo, Dep::Is("dioxus"), "dioxus", D),
    (Eco::Cargo, Dep::Is("egui"), "egui", D),
    (Eco::Cargo, Dep::Is("eframe"), "egui", D),
    (Eco::Cargo, Dep::Is("iced"), "iced", D),
    (Eco::Cargo, Dep::Is("gtk"), "gtk", D),
    (Eco::Cargo, Dep::Is("gtk4"), "gtk", D),
    (Eco::Cargo, Dep::Is("reqwest"), "reqwest", D),
    (Eco::Cargo, Dep::Is("clap"), "clap", D),
    (Eco::Cargo, Dep::Is("wasm-bindgen"), "webassembly", D),
    (Eco::Cargo, Dep::Is("tonic"), "grpc", D),
    (Eco::Cargo, Dep::Is("sqlx"), "sqlx", D),
    (Eco::Cargo, Dep::Is("diesel"), "diesel", D),
    (Eco::Cargo, Dep::Is("sea-orm"), "sea-orm", D),
    (Eco::Cargo, Dep::Is("rusqlite"), "sqlite", I),
    (Eco::Cargo, Dep::Is("tokio-postgres"), "postgresql", I),
    (Eco::Cargo, Dep::Is("postgres"), "postgresql", I),
    (Eco::Cargo, Dep::Is("redis"), "redis", I),
    (Eco::Cargo, Dep::Is("mongodb"), "mongodb", I),
    (Eco::PyPI, Dep::Is("django"), "django", D),
    (Eco::PyPI, Dep::Is("flask"), "flask", D),
    (Eco::PyPI, Dep::Is("fastapi"), "fastapi", D),
    (Eco::PyPI, Dep::Is("pydantic"), "pydantic", D),
    (Eco::PyPI, Dep::Is("celery"), "celery", D),
    (Eco::PyPI, Dep::Is("streamlit"), "streamlit", D),
    (Eco::PyPI, Dep::Is("numpy"), "numpy", D),
    (Eco::PyPI, Dep::Is("pandas"), "pandas", D),
    (Eco::PyPI, Dep::Is("polars"), "polars", D),
    (Eco::PyPI, Dep::Is("matplotlib"), "matplotlib", D),
    (Eco::PyPI, Dep::Is("torch"), "pytorch", D),
    (Eco::PyPI, Dep::Is("tensorflow"), "tensorflow", D),
    (Eco::PyPI, Dep::Is("scikit-learn"), "scikit-learn", D),
    (Eco::PyPI, Dep::Is("transformers"), "transformers", D),
    (Eco::PyPI, Dep::Is("langchain"), "langchain", D),
    (Eco::PyPI, Dep::Is("opencv-python"), "opencv", D),
    (Eco::PyPI, Dep::Is("jupyter"), "jupyter", D),
    (Eco::PyPI, Dep::Is("jupyterlab"), "jupyter", D),
    (Eco::PyPI, Dep::Is("scrapy"), "scrapy", D),
    (Eco::PyPI, Dep::Is("selenium"), "selenium", D),
    (Eco::PyPI, Dep::Is("playwright"), "playwright", D),
    (Eco::PyPI, Dep::Is("pytest"), "pytest", D),
    (Eco::PyPI, Dep::Is("sqlalchemy"), "sqlalchemy", D),
    (Eco::PyPI, Dep::Is("psycopg"), "postgresql", I),
    (Eco::PyPI, Dep::Is("psycopg2"), "postgresql", I),
    (Eco::PyPI, Dep::Is("psycopg2-binary"), "postgresql", I),
    (Eco::PyPI, Dep::Is("asyncpg"), "postgresql", I),
    (Eco::PyPI, Dep::Is("pymysql"), "mysql", I),
    (Eco::PyPI, Dep::Is("mysqlclient"), "mysql", I),
    (Eco::PyPI, Dep::Is("redis"), "redis", I),
    (Eco::PyPI, Dep::Is("pymongo"), "mongodb", I),
    (Eco::Go, Dep::Under("github.com/gin-gonic/gin"), "gin", D),
    (Eco::Go, Dep::Under("github.com/labstack/echo"), "echo", D),
    (Eco::Go, Dep::Under("github.com/gofiber/fiber"), "fiber", D),
    (Eco::Go, Dep::Under("github.com/go-chi/chi"), "chi", D),
    (Eco::Go, Dep::Is("gorm.io/gorm"), "gorm", D),
    (Eco::Go, Dep::Is("github.com/spf13/cobra"), "cobra", D),
    (
        Eco::Go,
        Dep::Is("github.com/charmbracelet/bubbletea"),
        "bubbletea",
        D,
    ),
    (Eco::Go, Dep::Is("google.golang.org/grpc"), "grpc", D),
    (Eco::Go, Dep::Under("github.com/jackc/pgx"), "postgresql", I),
    (Eco::Go, Dep::Is("github.com/lib/pq"), "postgresql", I),
    (
        Eco::Go,
        Dep::Is("github.com/go-sql-driver/mysql"),
        "mysql",
        I,
    ),
    (Eco::Go, Dep::Under("github.com/redis/go-redis"), "redis", I),
    (Eco::Go, Dep::Under("github.com/go-redis/redis"), "redis", I),
    (
        Eco::Go,
        Dep::Under("go.mongodb.org/mongo-driver"),
        "mongodb",
        I,
    ),
    (Eco::Go, Dep::Is("github.com/mattn/go-sqlite3"), "sqlite", I),
    (Eco::Go, Dep::Is("modernc.org/sqlite"), "sqlite", I),
    (Eco::Composer, Dep::Is("laravel/framework"), "laravel", D),
    (
        Eco::Composer,
        Dep::Is("symfony/framework-bundle"),
        "symfony",
        D,
    ),
    (Eco::Composer, Dep::Is("slim/slim"), "slim", D),
    (Eco::Composer, Dep::Is("doctrine/orm"), "doctrine", D),
    (Eco::Composer, Dep::Is("livewire/livewire"), "livewire", D),
    (Eco::Composer, Dep::Is("phpunit/phpunit"), "phpunit", D),
    (Eco::Gems, Dep::Is("rails"), "rails", D),
    (Eco::Gems, Dep::Is("sinatra"), "sinatra", D),
    (Eco::Gems, Dep::Is("rspec"), "rspec", D),
    (Eco::Gems, Dep::Is("sidekiq"), "sidekiq", D),
    (Eco::Gems, Dep::Is("pg"), "postgresql", I),
];

/// Compose service images (the last path segment, without tag).
const IMAGE_RULES: &[(&str, &str)] = &[
    ("postgres", "postgresql"),
    ("postgresql", "postgresql"),
    ("postgis", "postgresql"),
    ("mysql", "mysql"),
    ("mariadb", "mariadb"),
    ("mongo", "mongodb"),
    ("mongodb", "mongodb"),
    ("redis", "redis"),
    ("elasticsearch", "elasticsearch"),
    ("clickhouse-server", "clickhouse"),
    ("memcached", "memcached"),
    ("rabbitmq", "rabbitmq"),
    ("kafka", "kafka"),
    ("cp-kafka", "kafka"),
    ("minio", "minio"),
    ("nginx", "nginx"),
];

/// Directories whose files say nothing about the project's own stack.
const IGNORED_DIRS: &[&str] = &[
    "node_modules",
    "vendor",
    "third_party",
    "third-party",
    "external",
    "target",
    "dist",
    "build",
    "out",
    ".venv",
    "venv",
    "env",
    "site-packages",
    "examples",
    "example",
    "samples",
    "fixtures",
    "testdata",
    "test-data",
    "__fixtures__",
    "templates",
    "template",
];

/// Compose files (read for `image:` lines).
const COMPOSE_FILES: &[&str] = &[
    "docker-compose.yml",
    "docker-compose.yaml",
    "compose.yml",
    "compose.yaml",
];

/// Manifests whose content is read.
const MANIFESTS: &[&str] = &[
    "package.json",
    "Cargo.toml",
    "pyproject.toml",
    "requirements.txt",
    "go.mod",
    "composer.json",
    "Gemfile",
    "docker-compose.yml",
    "docker-compose.yaml",
    "compose.yml",
    "compose.yaml",
];

/// Splits `a/b/file` into the file name and whether the path counts.
fn usable(path: &str) -> Option<&str> {
    let parts: Vec<&str> = path.split('/').collect();
    if parts.len() > MAX_DEPTH + 1 || parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    let (file, dirs) = parts.split_last()?;
    if dirs
        .iter()
        .any(|d| IGNORED_DIRS.contains(&d.to_ascii_lowercase().as_str()))
    {
        return None;
    }
    Some(file)
}

/// The manifests worth downloading among `paths`: shallowest first, at most
/// [`MAX_MANIFESTS`].
pub fn manifests_to_fetch(paths: &[String]) -> Vec<String> {
    let mut found: Vec<&String> = paths
        .iter()
        .filter(|p| usable(p).is_some_and(|file| MANIFESTS.contains(&file)))
        .collect();
    found.sort_by_key(|p| (p.matches('/').count(), p.as_str()));
    found.into_iter().take(MAX_MANIFESTS).cloned().collect()
}

/// Everything known about one repository's contents.
#[derive(Debug, Clone, Copy, Default)]
pub struct Contents<'a> {
    /// File paths (from the repository tree).
    pub paths: &'a [String],
    /// Downloaded manifests: (path, text).
    pub manifests: &'a [(String, String)],
    /// Bytes per language (GitHub's languages API).
    pub languages: &'a [(String, u64)],
    pub topics: &'a [String],
}

/// Collects evidence per technology.
#[derive(Default)]
struct Found {
    by_id: BTreeMap<String, Detection>,
}

impl Found {
    fn add(&mut self, id: &str, evidence: Evidence, confidence: Confidence) {
        let (name, kind) = lookup(id).map_or_else(
            || (id.to_owned(), TechKind::Language),
            |t| (t.name.to_owned(), t.kind),
        );
        let key = lookup(id).map_or_else(|| id.to_ascii_lowercase(), |t| t.id.to_owned());
        let entry = self.by_id.entry(key.clone()).or_insert_with(|| Detection {
            id: key,
            name,
            kind,
            confidence,
            evidence: Vec::new(),
        });
        entry.confidence = entry.confidence.min(confidence);
        if !entry.evidence.contains(&evidence) {
            entry.evidence.push(evidence);
        }
    }

    fn finish(self) -> Vec<Detection> {
        let mut out: Vec<Detection> = self
            .by_id
            .into_values()
            .map(|mut d| {
                // Strongest evidence first, then a few of them.
                d.evidence.sort_by_key(Evidence::confidence);
                d.evidence.truncate(MAX_EVIDENCE);
                d
            })
            .collect();
        out.sort_by(|a, b| {
            (a.confidence, a.kind, a.name.to_lowercase()).cmp(&(
                b.confidence,
                b.kind,
                b.name.to_lowercase(),
            ))
        });
        out
    }
}

/// Every technology the contents show, detected first.
pub fn detect(contents: Contents<'_>) -> Vec<Detection> {
    let mut found = Found::default();
    detect_languages(&mut found, contents.languages);
    for path in contents.paths {
        let Some(file) = usable(path) else { continue };
        for (pat, id) in FILE_RULES {
            if pat.matches(path, file) {
                found.add(id, Evidence::File { path: path.clone() }, D);
            }
        }
    }
    for (path, text) in contents.manifests {
        if text.len() > MAX_MANIFEST_BYTES {
            continue;
        }
        let file = path.rsplit('/').next().unwrap_or(path);
        if COMPOSE_FILES.contains(&file) {
            for image in compose_images(text) {
                let base = image_base(&image);
                if let Some((_, id)) = IMAGE_RULES.iter().find(|(name, _)| *name == base) {
                    let file = path.clone();
                    found.add(id, Evidence::Service { file, image }, D);
                }
            }
            continue;
        }
        let Some((eco, packages)) = dependencies(file, text) else {
            continue;
        };
        for package in packages {
            for (rule_eco, dep, id, confidence) in DEP_RULES {
                if *rule_eco == eco && dep.matches(&package) {
                    let evidence = Evidence::Dependency {
                        manifest: path.clone(),
                        package: package.clone(),
                    };
                    found.add(id, evidence, *confidence);
                }
            }
        }
    }
    for topic in contents.topics {
        if let Some(t) = lookup(topic) {
            found.add(
                t.id,
                Evidence::Topic {
                    topic: topic.clone(),
                },
                I,
            );
        }
    }
    found.finish()
}

fn detect_languages(found: &mut Found, languages: &[(String, u64)]) {
    let total: u64 = languages.iter().map(|(_, b)| b).sum();
    if total == 0 {
        return;
    }
    for (name, bytes) in languages {
        let permille = u32::try_from(bytes.saturating_mul(1000) / total).unwrap_or(1000);
        if permille < MIN_LANGUAGE_PERMILLE {
            continue;
        }
        let evidence = Evidence::Language {
            bytes: *bytes,
            permille,
        };
        // Dockerfile and Makefile are languages to GitHub, tools here.
        let id = lookup(name).map_or_else(|| name.clone(), |t| t.id.to_owned());
        match lookup(name) {
            Some(_) => found.add(&id, evidence, D),
            None => {
                found
                    .by_id
                    .entry(name.to_ascii_lowercase())
                    .or_insert_with(|| Detection {
                        id: name.to_ascii_lowercase(),
                        name: crate::text::clean(name, 40),
                        kind: TechKind::Language,
                        confidence: D,
                        evidence: vec![evidence],
                    });
            }
        }
    }
}

/// `image: postgres:16-alpine` lines of a compose file.
fn compose_images(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.trim().strip_prefix("image:"))
        .map(|v| v.trim().trim_matches(|c| c == '"' || c == '\'').to_owned())
        .filter(|v| !v.is_empty() && !v.contains('$'))
        .take(50)
        .collect()
}

/// `docker.io/library/postgres:16@sha256:…` → `postgres`.
fn image_base(image: &str) -> String {
    let no_digest = image.split('@').next().unwrap_or(image);
    let last = no_digest.rsplit('/').next().unwrap_or(no_digest);
    last.split(':').next().unwrap_or(last).to_ascii_lowercase()
}

/// Packages a manifest declares.
fn dependencies(file: &str, text: &str) -> Option<(Eco, Vec<String>)> {
    Some(match file {
        "package.json" => (Eco::Npm, json_keys(text, &DEP_TABLES_NPM)),
        "composer.json" => (Eco::Composer, json_keys(text, &["require", "require-dev"])),
        "Cargo.toml" => (Eco::Cargo, cargo_dependencies(text)),
        "pyproject.toml" => (Eco::PyPI, pyproject_dependencies(text)),
        "requirements.txt" => (Eco::PyPI, requirements(text)),
        "go.mod" => (Eco::Go, go_requires(text)),
        "Gemfile" => (Eco::Gems, gems(text)),
        _ => return None,
    })
}

const DEP_TABLES_NPM: [&str; 4] = [
    "dependencies",
    "devDependencies",
    "peerDependencies",
    "optionalDependencies",
];

fn json_keys(text: &str, tables: &[&str]) -> Vec<String> {
    let Ok(serde_json::Value::Object(root)) = serde_json::from_str(text) else {
        return Vec::new();
    };
    tables
        .iter()
        .filter_map(|t| root.get(*t)?.as_object())
        .flat_map(|o| o.keys().cloned())
        .collect()
}

/// Keys of every dependency table, using `package = "…"` renames.
fn cargo_dependencies(text: &str) -> Vec<String> {
    fn push<'a>(tables: &mut Vec<&'a toml::Table>, t: &'a toml::Table) {
        for key in ["dependencies", "dev-dependencies", "build-dependencies"] {
            if let Some(deps) = t.get(key).and_then(toml::Value::as_table) {
                tables.push(deps);
            }
        }
    }
    let Ok(root) = toml::from_str::<toml::Table>(text) else {
        return Vec::new();
    };
    let mut tables: Vec<&toml::Table> = Vec::new();
    push(&mut tables, &root);
    if let Some(ws) = root.get("workspace").and_then(toml::Value::as_table) {
        push(&mut tables, ws);
    }
    if let Some(targets) = root.get("target").and_then(toml::Value::as_table) {
        for target in targets.values().filter_map(toml::Value::as_table) {
            push(&mut tables, target);
        }
    }
    tables
        .into_iter()
        .flat_map(|deps| {
            deps.iter().map(|(name, spec)| {
                spec.get("package")
                    .and_then(toml::Value::as_str)
                    .unwrap_or(name)
                    .to_owned()
            })
        })
        .collect()
}

/// PEP 503 normalized name of a PEP 508 requirement (`Django>=5` → `django`).
fn pep508_name(requirement: &str) -> Option<String> {
    let name: String = requirement
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect();
    (!name.is_empty()).then(|| name.to_ascii_lowercase().replace(['_', '.'], "-"))
}

fn pyproject_dependencies(text: &str) -> Vec<String> {
    let Ok(root) = toml::from_str::<toml::Table>(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let strings = |v: &toml::Value| -> Vec<String> {
        v.as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| pep508_name(r.as_str()?))
            .collect()
    };
    if let Some(project) = root.get("project").and_then(toml::Value::as_table) {
        if let Some(deps) = project.get("dependencies") {
            out.extend(strings(deps));
        }
        if let Some(extra) = project
            .get("optional-dependencies")
            .and_then(toml::Value::as_table)
        {
            out.extend(extra.values().flat_map(strings));
        }
    }
    if let Some(groups) = root
        .get("dependency-groups")
        .and_then(toml::Value::as_table)
    {
        out.extend(groups.values().flat_map(strings));
    }
    if let Some(poetry) = root
        .get("tool")
        .and_then(|t| t.get("poetry"))
        .and_then(toml::Value::as_table)
    {
        let keys = |t: Option<&toml::Value>| -> Vec<String> {
            t.and_then(toml::Value::as_table)
                .map(|t| t.keys().filter_map(|k| pep508_name(k)).collect())
                .unwrap_or_default()
        };
        out.extend(keys(poetry.get("dependencies")));
        out.extend(keys(poetry.get("dev-dependencies")));
        if let Some(groups) = poetry.get("group").and_then(toml::Value::as_table) {
            for group in groups.values() {
                out.extend(keys(group.get("dependencies")));
            }
        }
    }
    out.retain(|n| n != "python");
    out
}

fn requirements(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| l.split('#').next().unwrap_or_default().trim())
        .filter(|l| !l.is_empty() && !l.starts_with('-'))
        .filter_map(pep508_name)
        .collect()
}

fn go_requires(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_block = false;
    for line in text.lines() {
        let line = line.split("//").next().unwrap_or_default().trim();
        if in_block {
            if line == ")" {
                in_block = false;
            } else if let Some(module) = line.split_whitespace().next() {
                out.push(module.to_owned());
            }
        } else if line == "require (" || line == "require(" {
            in_block = true;
        } else if let Some(rest) = line.strip_prefix("require ")
            && let Some(module) = rest.split_whitespace().next()
        {
            out.push(module.to_owned());
        }
    }
    out
}

fn gems(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| l.trim().strip_prefix("gem "))
        .filter_map(|rest| {
            let rest = rest.trim_start();
            let quote = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
            let name: String = rest[1..].chars().take_while(|c| *c != quote).collect();
            (!name.is_empty()).then_some(name)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    fn find<'a>(found: &'a [Detection], id: &str) -> Option<&'a Detection> {
        found.iter().find(|d| d.id == id)
    }

    #[test]
    fn characteristic_files_are_detected() {
        let files = paths(&[
            "Cargo.toml",
            "web/package.json",
            "web/bun.lockb",
            "Dockerfile",
            "deploy/compose.yaml",
            "drizzle.config.ts",
            ".github/workflows/ci.yml",
            "go.mod",
            "composer.json",
        ]);
        let found = detect(Contents {
            paths: &files,
            ..Contents::default()
        });
        for id in [
            "rust",
            "nodejs",
            "bun",
            "docker",
            "docker-compose",
            "drizzle",
            "github-actions",
            "go",
            "php",
            "composer",
        ] {
            let d = find(&found, id).unwrap_or_else(|| panic!("{id} not detected"));
            assert_eq!(d.confidence, Confidence::Detected, "{id}");
        }
        let docker = find(&found, "docker").unwrap();
        assert_eq!(
            docker.evidence,
            [Evidence::File {
                path: "Dockerfile".into()
            }]
        );
    }

    #[test]
    fn vendored_example_and_deep_files_do_not_count() {
        let files = paths(&[
            "node_modules/react/package.json",
            "examples/docker/Dockerfile",
            "vendor/laravel/composer.json",
            "a/b/c/d/e/Cargo.toml",
            "docs/Cargo.toml.md",
            "my-Dockerfile-notes.txt",
            ".github/workflows/nested/x.yml",
            "Makefile.am",
        ]);
        let found = detect(Contents {
            paths: &files,
            ..Contents::default()
        });
        assert_eq!(found, vec![], "nothing here is the project's own stack");
    }

    #[test]
    fn manifests_declare_frameworks_and_imply_databases() {
        let package = r#"{"dependencies":{"next":"15","react":"19","pg":"8","drizzle-orm":"1"},
            "devDependencies":{"typescript":"5","vitest":"3"},"scripts":{"react":"not a dep"}}"#;
        let cargo = r#"
            [package]
            name = "app"
            [dependencies]
            axum = "0.8"
            db = { package = "sqlx", version = "0.9" }
            [target.'cfg(unix)'.dependencies]
            rusqlite = "0.37"
        "#;
        let manifests = vec![
            ("package.json".to_owned(), package.to_owned()),
            ("server/Cargo.toml".to_owned(), cargo.to_owned()),
        ];
        let found = detect(Contents {
            manifests: &manifests,
            ..Contents::default()
        });
        assert_eq!(
            find(&found, "nextjs").unwrap().confidence,
            Confidence::Detected
        );
        assert_eq!(
            find(&found, "react").unwrap().confidence,
            Confidence::Detected
        );
        assert_eq!(
            find(&found, "drizzle").unwrap().confidence,
            Confidence::Detected
        );
        assert_eq!(
            find(&found, "axum").unwrap().confidence,
            Confidence::Detected
        );
        assert!(find(&found, "sqlx").is_some(), "renamed dependency");
        let pg = find(&found, "postgresql").unwrap();
        assert_eq!(pg.confidence, Confidence::Inferred, "a driver is indirect");
        assert_eq!(
            pg.evidence,
            [Evidence::Dependency {
                manifest: "package.json".into(),
                package: "pg".into()
            }]
        );
        assert_eq!(
            find(&found, "sqlite").unwrap().confidence,
            Confidence::Inferred
        );
        assert!(find(&found, "vitest").is_some());
    }

    #[test]
    fn a_compose_service_is_direct_evidence_of_the_database() {
        let compose = "services:\n  db:\n    image: \"postgres:16-alpine\"\n  cache:\n    image: docker.io/library/redis:7@sha256:abc\n  app:\n    image: ${APP_IMAGE}\n";
        let manifests = [("compose.yaml".to_owned(), compose.to_owned())];
        let package = vec![(
            "package.json".to_owned(),
            r#"{"dependencies":{"pg":"8"}}"#.to_owned(),
        )];
        let all: Vec<(String, String)> = manifests.iter().chain(&package).cloned().collect();
        let found = detect(Contents {
            manifests: &all,
            ..Contents::default()
        });
        let pg = find(&found, "postgresql").unwrap();
        assert_eq!(pg.confidence, Confidence::Detected, "the service wins");
        assert_eq!(pg.evidence.len(), 2);
        assert_eq!(
            find(&found, "redis").unwrap().confidence,
            Confidence::Detected
        );
    }

    #[test]
    fn python_go_php_and_ruby_manifests() {
        let pyproject = r#"
            [project]
            dependencies = ["Django>=5.0", "psycopg[binary]~=3.2", "python-dotenv"]
            [project.optional-dependencies]
            test = ["pytest>=8"]
            [tool.poetry.dependencies]
            python = "^3.12"
            FastAPI = "*"
        "#;
        let gomod = "module x\n\ngo 1.23\n\nrequire github.com/spf13/cobra v1.8.0\nrequire (\n\tgithub.com/labstack/echo/v4 v4.12.0 // indirect\n\tgithub.com/jackc/pgx/v5 v5.6.0\n\tgithub.com/echoes/thing v1.0.0\n)\n";
        let composer = r#"{"require":{"php":"^8.3","laravel/framework":"^11"}}"#;
        let gemfile =
            "source 'https://rubygems.org'\ngem \"rails\", \"~> 8.0\"\n# gem 'sinatra'\ngem 'pg'\n";
        let requirements = "numpy==2.1 # math\n-r base.txt\npandas\n";
        let manifests: Vec<(String, String)> = [
            ("pyproject.toml", pyproject),
            ("go.mod", gomod),
            ("composer.json", composer),
            ("Gemfile", gemfile),
            ("requirements.txt", requirements),
        ]
        .iter()
        .map(|(p, t)| ((*p).to_owned(), (*t).to_owned()))
        .collect();
        let found = detect(Contents {
            manifests: &manifests,
            ..Contents::default()
        });
        for id in [
            "django", "fastapi", "pytest", "cobra", "echo", "laravel", "rails", "numpy", "pandas",
        ] {
            assert!(find(&found, id).is_some(), "{id}");
        }
        assert!(find(&found, "sinatra").is_none(), "commented out");
        assert_eq!(find(&found, "postgresql").unwrap().evidence.len(), 3);
        assert_eq!(gems(gemfile), ["rails", "pg"]);
        assert!(!go_requires(gomod).contains(&"go".to_owned()));
    }

    #[test]
    fn languages_and_topics() {
        let languages = vec![
            ("Rust".to_owned(), 90_000),
            ("Shell".to_owned(), 500),
            ("Dockerfile".to_owned(), 9_500),
            ("Zig".to_owned(), 0),
        ];
        let topics = paths(&["cli", "postgres", "k8s"]);
        let found = detect(Contents {
            languages: &languages,
            topics: &topics,
            ..Contents::default()
        });
        let rust = find(&found, "rust").unwrap();
        assert_eq!(
            rust.evidence,
            [Evidence::Language {
                bytes: 90_000,
                permille: 900
            }]
        );
        assert!(find(&found, "shell").is_none(), "below 1 % of the code");
        assert!(find(&found, "zig").is_none());
        assert_eq!(
            find(&found, "docker").unwrap().kind,
            TechKind::Infrastructure
        );
        assert_eq!(
            find(&found, "postgresql").unwrap().confidence,
            Confidence::Inferred
        );
        assert_eq!(
            find(&found, "kubernetes").unwrap().confidence,
            Confidence::Inferred
        );
        assert!(find(&found, "cli").is_none(), "not a technology");
        assert_eq!(found[0].confidence, Confidence::Detected, "detected first");
    }

    #[test]
    fn unknown_languages_are_kept_by_name() {
        let languages = vec![("Zig".to_owned(), 10)];
        let found = detect(Contents {
            languages: &languages,
            ..Contents::default()
        });
        assert_eq!(found[0].id, "zig");
        assert_eq!(found[0].name, "Zig");
        assert_eq!(found[0].kind, TechKind::Language);
    }

    #[test]
    fn dependency_prefixes_stop_at_path_boundaries() {
        assert!(Dep::Under("github.com/labstack/echo").matches("github.com/labstack/echo/v4"));
        assert!(Dep::Under("github.com/labstack/echo").matches("github.com/labstack/echo"));
        assert!(!Dep::Under("github.com/labstack/echo").matches("github.com/labstack/echoes"));
        assert!(Dep::Under("@trpc/").matches("@trpc/server"));
        assert!(!Dep::Under("@trpc/").matches("@trpcx/server"));
        assert!(!Dep::Is("react").matches("react-dom-x"));
    }

    #[test]
    fn manifests_are_chosen_shallow_first_and_bounded() {
        let mut files = paths(&[
            "apps/web/package.json",
            "package.json",
            "node_modules/x/package.json",
            "README.md",
            "compose.yaml",
        ]);
        for i in 0..20 {
            files.push(format!("pkgs/p{i:02}/package.json"));
        }
        let chosen = manifests_to_fetch(&files);
        assert_eq!(chosen.len(), MAX_MANIFESTS);
        assert_eq!(chosen[0], "compose.yaml");
        assert_eq!(chosen[1], "package.json");
        assert!(!chosen.iter().any(|p| p.contains("node_modules")));
    }

    #[test]
    fn malformed_manifests_are_ignored() {
        let manifests = vec![
            ("package.json".to_owned(), "{not json".to_owned()),
            ("Cargo.toml".to_owned(), "[[[".to_owned()),
            ("pyproject.toml".to_owned(), "x = ".to_owned()),
        ];
        assert_eq!(
            detect(Contents {
                manifests: &manifests,
                ..Contents::default()
            }),
            vec![]
        );
    }

    #[test]
    fn evidence_reads_as_a_sentence() {
        assert_eq!(
            Evidence::Language {
                bytes: 2048,
                permille: 125
            }
            .describe(),
            "12.5% of the code (2 KB)"
        );
        assert_eq!(
            Evidence::Dependency {
                manifest: "package.json".into(),
                package: "react".into()
            }
            .describe(),
            "react in package.json"
        );
    }

    #[test]
    fn catalog_ids_are_unique_and_rules_point_to_the_catalog() {
        let mut ids: Vec<&str> = CATALOG.iter().map(|t| t.id).collect();
        ids.sort_unstable();
        let before = ids.len();
        ids.dedup();
        assert_eq!(before, ids.len(), "duplicate ids");
        for (_, id) in FILE_RULES {
            assert!(lookup(id).is_some(), "{id}");
        }
        for (_, _, id, _) in DEP_RULES {
            assert!(lookup(id).is_some(), "{id}");
        }
        for (_, id) in IMAGE_RULES {
            assert!(lookup(id).is_some(), "{id}");
        }
    }

    #[test]
    fn descriptions_name_technologies_only_with_unambiguous_words() {
        let found = from_description("A Rust TUI on PostgreSQL; express your ideas, go!");
        let ids: Vec<&str> = found.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, ["rust", "postgresql"]);
        assert!(found.iter().all(|d| d.confidence == Confidence::Inferred));
        assert_eq!(
            found[1].evidence[0].describe(),
            "\"postgresql\" in the description"
        );
        assert_eq!(
            from_description("Ideas for the next C level meeting"),
            Vec::new()
        );
        assert!(text_terms(lookup("go").unwrap()).contains(&"golang".to_owned()));
        assert!(!text_terms(lookup("go").unwrap()).contains(&"go".to_owned()));
    }
}

//! The Docker services `rsail docker` can set up, by category. The compose definitions, images,
//! and health checks were tested working; MinIO's own images no longer exist, so it uses Chainguard's.

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Database,
    Cache,
    Storage,
    Search,
    Mail,
    Observability,
    Tools,
}

impl Category {
    pub const ALL: [Category; 7] = [
        Category::Database,
        Category::Cache,
        Category::Storage,
        Category::Search,
        Category::Mail,
        Category::Observability,
        Category::Tools,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Category::Database => "Database",
            Category::Cache => "Cache & queues",
            Category::Storage => "S3 storage",
            Category::Search => "Search",
            Category::Mail => "Mail",
            Category::Observability => "Observability",
            Category::Tools => "Dev tools",
        }
    }

    /// Stable machine-readable name, used in JSON output.
    pub fn slug(self) -> &'static str {
        match self {
            Category::Database => "database",
            Category::Cache => "cache",
            Category::Storage => "storage",
            Category::Search => "search",
            Category::Mail => "mail",
            Category::Observability => "observability",
            Category::Tools => "tools",
        }
    }

    /// The install flag that picks from this category.
    pub fn flag(self) -> &'static str {
        match self {
            Category::Database => "--db",
            Category::Cache => "--cache",
            Category::Storage => "--s3",
            Category::Search => "--search",
            Category::Mail => "--mail",
            Category::Observability => "--tracing",
            Category::Tools => "--tools",
        }
    }

    /// The picker's question for this category.
    pub fn question(self) -> &'static str {
        match self {
            Category::Database => "Which database would you like to use?",
            Category::Cache => "Which cache and queue store would you like to use?",
            Category::Storage => "Which S3-compatible storage would you like to use?",
            Category::Search => "Which search engine would you like to use?",
            Category::Mail => "Which mail catchers would you like? (space to toggle)",
            Category::Observability => "Would you like a trace viewer? (space to toggle)",
            Category::Tools => "Which dev tools would you like? (space to toggle)",
        }
    }

    /// Categories where the services share ports or env vars, so only one can be picked.
    pub fn single(self) -> bool {
        matches!(
            self,
            Category::Database | Category::Cache | Category::Storage | Category::Search
        )
    }

    pub fn services(self) -> impl Iterator<Item = &'static Service> {
        ALL.iter().filter(move |s| s.category == self)
    }
}

pub struct Service {
    pub id: &'static str,
    pub description: &'static str,
    pub category: Category,
    /// Web UI, shown after install.
    pub url: Option<&'static str>,
    /// Empty for a program that runs outside Docker.
    pub compose: &'static str,
    pub volume: Option<&'static str>,
    pub env: &'static [(&'static str, &'static str)],
    /// `laravel-rust` Cargo feature the app needs to use this service.
    pub feature: Option<&'static str>,
    pub note: Option<&'static str>,
}

pub const POSTBOX: &str = "postbox";
pub const POSTBOX_PROGRAM: &str = "postbox-program";

const POSTBOX_ENV: &[(&str, &str)] = &[
    ("RESEND_BASE_URL", "http://localhost:8026"),
    ("MAIL_MAILER", "resend"),
    ("RESEND_API_KEY", "re_local"),
];

/// Whether `id` is Postbox, in a container or not.
pub fn is_postbox(id: &str) -> bool {
    [POSTBOX, POSTBOX_PROGRAM].contains(&id)
}

pub const ALL: &[Service] = &[
    Service {
        id: "postgres",
        description: "PostgreSQL 17 database",
        category: Category::Database,
        url: None,
        compose: r#"  postgres:
    image: postgres:17-alpine
    environment:
      POSTGRES_USER: postgres
      POSTGRES_PASSWORD: password
      POSTGRES_DB: laravel
    ports:
      - "127.0.0.1:${FORWARD_DB_PORT:-5432}:5432"
    volumes:
      - postgres-data:/var/lib/postgresql/data
    healthcheck:
      test: ["CMD-SHELL", "pg_isready -U postgres -d laravel"]
      interval: 5s
      timeout: 5s
      retries: 10
    restart: unless-stopped
"#,
        volume: Some("postgres-data"),
        env: &[
            ("DB_CONNECTION", "postgres"),
            ("DATABASE_URL", "postgres://postgres:password@127.0.0.1:5432/laravel"),
        ],
        feature: Some("database-postgres"),
        note: None,
    },
    Service {
        id: "mysql",
        description: "MySQL 8.4 database",
        category: Category::Database,
        url: None,
        compose: r#"  mysql:
    image: mysql:8.4
    environment:
      MYSQL_ROOT_PASSWORD: password
      MYSQL_DATABASE: laravel
      MYSQL_USER: laravel
      MYSQL_PASSWORD: password
    ports:
      - "127.0.0.1:${FORWARD_DB_PORT:-3306}:3306"
    volumes:
      - mysql-data:/var/lib/mysql
    healthcheck:
      test: ["CMD", "mysqladmin", "ping", "-h", "localhost", "-ppassword"]
      interval: 5s
      timeout: 5s
      retries: 20
    restart: unless-stopped
"#,
        volume: Some("mysql-data"),
        env: &[
            ("DB_CONNECTION", "mysql"),
            ("DATABASE_URL", "mysql://laravel:password@127.0.0.1:3306/laravel"),
        ],
        feature: Some("database-mysql"),
        note: Some("src/config/database.rs may only register a `postgres` connection; check it matches DB_CONNECTION."),
    },
    Service {
        id: "mariadb",
        description: "MariaDB 11 database",
        category: Category::Database,
        url: None,
        compose: r#"  mariadb:
    image: mariadb:11
    environment:
      MARIADB_ROOT_PASSWORD: password
      MARIADB_DATABASE: laravel
      MARIADB_USER: laravel
      MARIADB_PASSWORD: password
    ports:
      - "127.0.0.1:${FORWARD_DB_PORT:-3306}:3306"
    volumes:
      - mariadb-data:/var/lib/mysql
    healthcheck:
      test: ["CMD", "healthcheck.sh", "--connect", "--innodb_initialized"]
      interval: 5s
      timeout: 5s
      retries: 20
    restart: unless-stopped
"#,
        volume: Some("mariadb-data"),
        env: &[
            ("DB_CONNECTION", "mariadb"),
            ("DATABASE_URL", "mariadb://laravel:password@127.0.0.1:3306/laravel"),
        ],
        feature: Some("database-mysql"),
        note: Some("src/config/database.rs may only register a `postgres` connection; check it matches DB_CONNECTION."),
    },
    Service {
        id: "redis",
        description: "Redis 8 for cache, queues and sessions",
        category: Category::Cache,
        url: None,
        compose: r#"  redis:
    image: redis:8-alpine
    command: ["redis-server", "--appendonly", "yes"]
    ports:
      - "127.0.0.1:${FORWARD_REDIS_PORT:-6379}:6379"
    volumes:
      - redis-data:/data
    healthcheck:
      test: ["CMD", "redis-cli", "ping"]
      interval: 5s
      timeout: 3s
      retries: 10
    restart: unless-stopped
"#,
        volume: Some("redis-data"),
        env: &[("REDIS_URL", "redis://127.0.0.1:6379")],
        feature: Some("redis"),
        note: None,
    },
    Service {
        id: "valkey",
        description: "Valkey 8 (open-source Redis fork)",
        category: Category::Cache,
        url: None,
        compose: r#"  valkey:
    image: valkey/valkey:8-alpine
    command: ["valkey-server", "--appendonly", "yes"]
    ports:
      - "127.0.0.1:${FORWARD_REDIS_PORT:-6379}:6379"
    volumes:
      - valkey-data:/data
    healthcheck:
      test: ["CMD", "valkey-cli", "ping"]
      interval: 5s
      timeout: 3s
      retries: 10
    restart: unless-stopped
"#,
        volume: Some("valkey-data"),
        env: &[("REDIS_URL", "redis://127.0.0.1:6379")],
        feature: Some("redis"),
        note: None,
    },
    Service {
        id: "minio",
        description: "MinIO S3-compatible storage",
        category: Category::Storage,
        url: Some("http://localhost:9001"),
        compose: r#"  minio:
    # MinIO stopped publishing its own images; Chainguard still builds them.
    image: cgr.dev/chainguard/minio:latest
    command: ["server", "/data", "--console-address", ":9001"]
    environment:
      MINIO_ROOT_USER: minio
      MINIO_ROOT_PASSWORD: password
    ports:
      - "127.0.0.1:${FORWARD_S3_PORT:-9000}:9000"
      - "127.0.0.1:${FORWARD_S3_CONSOLE_PORT:-9001}:9001"
    volumes:
      - minio-data:/data
    healthcheck:
      test: ["CMD", "mc", "ready", "local"]
      interval: 5s
      timeout: 5s
      retries: 10
    restart: unless-stopped

  # One-shot: creates the bucket, then exits.
  minio-init:
    image: cgr.dev/chainguard/minio:latest
    depends_on:
      minio:
        condition: service_healthy
    environment:
      MC_CONFIG_DIR: /tmp/.mc
    entrypoint: >
      /bin/sh -c "
      mc alias set local http://minio:9000 minio password &&
      mc mb --ignore-existing local/laravel &&
      mc anonymous set download local/laravel/public
      "
    restart: "no"
"#,
        volume: Some("minio-data"),
        env: &[
            ("AWS_ACCESS_KEY_ID", "minio"),
            ("AWS_SECRET_ACCESS_KEY", "password"),
            ("AWS_DEFAULT_REGION", "us-east-1"),
            ("AWS_BUCKET", "laravel"),
            ("AWS_ENDPOINT", "http://127.0.0.1:9000"),
            ("AWS_URL", "http://127.0.0.1:9000/laravel"),
            ("AWS_USE_PATH_STYLE_ENDPOINT", "true"),
        ],
        feature: Some("s3"),
        note: Some("Set FILESYSTEM_DISK=s3 to make it the default disk."),
    },
    Service {
        id: "rustfs",
        description: "RustFS S3-compatible storage, written in Rust",
        category: Category::Storage,
        url: Some("http://localhost:9001/rustfs/console/"),
        compose: r#"  rustfs:
    image: rustfs/rustfs:1.0.7
    environment:
      RUSTFS_ACCESS_KEY: rustfs
      RUSTFS_SECRET_KEY: password
      RUSTFS_ADDRESS: ":9000"
      RUSTFS_CONSOLE_ENABLE: "true"
      RUSTFS_CONSOLE_ADDRESS: ":9001"
    ports:
      - "127.0.0.1:${FORWARD_S3_PORT:-9000}:9000"
      - "127.0.0.1:${FORWARD_S3_CONSOLE_PORT:-9001}:9001"
    volumes:
      - rustfs-data:/data
    healthcheck:
      test: ["CMD", "curl", "-fs", "http://localhost:9000/health"]
      interval: 5s
      timeout: 5s
      retries: 10
    restart: unless-stopped

  # One-shot: creates the bucket, then exits.
  rustfs-init:
    image: amazon/aws-cli:latest
    depends_on:
      rustfs:
        condition: service_healthy
    environment:
      AWS_ACCESS_KEY_ID: rustfs
      AWS_SECRET_ACCESS_KEY: password
      AWS_DEFAULT_REGION: us-east-1
    entrypoint: >
      /bin/sh -c "
      aws --endpoint-url http://rustfs:9000 s3api head-bucket --bucket laravel 2>/dev/null ||
      aws --endpoint-url http://rustfs:9000 s3 mb s3://laravel
      "
    restart: "no"
"#,
        volume: Some("rustfs-data"),
        env: &[
            ("AWS_ACCESS_KEY_ID", "rustfs"),
            ("AWS_SECRET_ACCESS_KEY", "password"),
            ("AWS_DEFAULT_REGION", "us-east-1"),
            ("AWS_BUCKET", "laravel"),
            ("AWS_ENDPOINT", "http://127.0.0.1:9000"),
            ("AWS_URL", "http://127.0.0.1:9000/laravel"),
            ("AWS_USE_PATH_STYLE_ENDPOINT", "true"),
        ],
        feature: Some("s3"),
        note: Some("Set FILESYSTEM_DISK=s3 to make it the default disk."),
    },
    Service {
        id: "mailpit",
        description: "Mailpit mail catcher (local Mailtrap)",
        category: Category::Mail,
        url: Some("http://localhost:8025"),
        compose: r#"  mailpit:
    image: axllent/mailpit:latest
    environment:
      MP_SMTP_AUTH_ACCEPT_ANY: 1
      MP_SMTP_AUTH_ALLOW_INSECURE: 1
      MP_MAX_MESSAGES: 5000
    ports:
      - "127.0.0.1:${FORWARD_MAILPIT_PORT:-1025}:1025"
      - "127.0.0.1:${FORWARD_MAILPIT_DASHBOARD_PORT:-8025}:8025"
    volumes:
      - mailpit-data:/data
    restart: unless-stopped
"#,
        volume: Some("mailpit-data"),
        env: &[("MAIL_HOST", "127.0.0.1"), ("MAIL_PORT", "1025")],
        feature: None,
        note: Some(
            "Laravel for Rust has no built-in SMTP mailer; mail reaches Mailpit only once you add an SMTP transport.",
        ),
    },
    Service {
        id: POSTBOX,
        description: "Postbox inbox for email sent through Resend",
        category: Category::Mail,
        url: Some("http://localhost:8026"),
        compose: r#"  postbox:
    build: https://github.com/trexrusty/postbox.git#v0.1.0
    image: postbox:0.1.0
    ports:
      - "127.0.0.1:${FORWARD_POSTBOX_PORT:-8026}:8026"
    volumes:
      - postbox-data:/data
    restart: unless-stopped
"#,
        volume: Some("postbox-data"),
        env: POSTBOX_ENV,
        feature: None,
        note: Some("Docker builds Postbox the first time it starts, which takes a few minutes."),
    },
    Service {
        id: POSTBOX_PROGRAM,
        description: "Postbox as a program, without Docker",
        category: Category::Mail,
        url: Some("http://localhost:8026"),
        compose: "",
        volume: None,
        env: POSTBOX_ENV,
        feature: None,
        note: None,
    },
    Service {
        id: "meilisearch",
        description: "Meilisearch search engine",
        category: Category::Search,
        url: Some("http://localhost:7700"),
        compose: r#"  meilisearch:
    image: getmeili/meilisearch:v1.15
    environment:
      MEILI_MASTER_KEY: masterKey
      MEILI_NO_ANALYTICS: "true"
      MEILI_ENV: development
    ports:
      - "127.0.0.1:${FORWARD_MEILISEARCH_PORT:-7700}:7700"
    volumes:
      - meilisearch-data:/meili_data
    restart: unless-stopped
"#,
        volume: Some("meilisearch-data"),
        env: &[
            ("SEARCH_ENGINE", "meilisearch"),
            ("MEILISEARCH_HOST", "http://127.0.0.1:7700"),
            ("MEILISEARCH_KEY", "masterKey"),
        ],
        feature: Some("search"),
        note: None,
    },
    Service {
        id: "typesense",
        description: "Typesense search engine",
        category: Category::Search,
        url: None,
        compose: r#"  typesense:
    image: typesense/typesense:29.0
    command: ["--data-dir", "/data", "--api-key", "xyz", "--enable-cors"]
    ports:
      - "127.0.0.1:${FORWARD_TYPESENSE_PORT:-8108}:8108"
    volumes:
      - typesense-data:/data
    restart: unless-stopped
"#,
        volume: Some("typesense-data"),
        env: &[
            ("SEARCH_ENGINE", "typesense"),
            ("TYPESENSE_HOST", "127.0.0.1"),
            ("TYPESENSE_PORT", "8108"),
            ("TYPESENSE_PROTOCOL", "http"),
            ("TYPESENSE_API_KEY", "xyz"),
        ],
        feature: Some("search"),
        note: None,
    },
    Service {
        id: "jaeger",
        description: "Jaeger trace viewer for OpenTelemetry",
        category: Category::Observability,
        url: Some("http://localhost:16686"),
        compose: r#"  jaeger:
    image: jaegertracing/jaeger:latest
    ports:
      - "127.0.0.1:${FORWARD_JAEGER_PORT:-16686}:16686"
      - "127.0.0.1:${FORWARD_OTLP_HTTP_PORT:-4318}:4318"
    restart: unless-stopped
"#,
        volume: None,
        env: &[("OTEL_EXPORTER_OTLP_ENDPOINT", "http://127.0.0.1:4318")],
        feature: None,
        note: None,
    },
    Service {
        id: "adminer",
        description: "Adminer database web UI",
        category: Category::Tools,
        url: Some("http://localhost:8081"),
        compose: r#"  adminer:
    image: adminer:latest
    environment:
      ADMINER_DEFAULT_SERVER: {db}
    ports:
      - "127.0.0.1:${FORWARD_ADMINER_PORT:-8081}:8080"
    restart: unless-stopped
"#,
        volume: None,
        env: &[],
        feature: None,
        note: None,
    },
];

pub const DEFAULTS: &[&str] = &["postgres", "redis", "rustfs", "mailpit"];

pub fn find(id: &str) -> Option<&'static Service> {
    ALL.iter().find(|s| s.id == id)
}

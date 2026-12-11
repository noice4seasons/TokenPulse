#![forbid(unsafe_code)]
pub mod accounts;
pub mod config;
pub mod dto;
pub mod models;
pub mod pricing;
pub mod quota;
pub mod sync;

#[cfg(test)]
mod tests {
    use super::{config::*, dto::*, models::*, pricing::*, quota::*};

    fn vector(input: u64, read: u64, write: u64, out: u64) -> TokenVector {
        TokenVector {
            input_tokens: input + read,
            non_cached_input_tokens: input,
            cache_read_tokens: read,
            cache_creation_tokens: write,
            output_tokens: out,
            reasoning_output_tokens: 0,
        }
    }
    fn unpriced(reason: UnpricedReason) -> PricingPrecision {
        PricingPrecision::Unpriced { reason }
    }
    #[test]
    fn utc_price_revisions() {
        let cut = 1785369600000;
        let t = vector(10, 0, 0, 0);
        for (name, before, after) in [
            ("gpt-5.6-terra", 25, 20),
            ("gpt-5.6-luna", 10, 2),
            ("gpt-5.6-sol", 50, 50),
        ] {
            let price = |at| estimate_usage_cost(name, at, &t, true).unwrap();
            assert_eq!(price(cut - 1).cost_micro_usd, before);
            assert_eq!(price(cut).cost_micro_usd, after);
            assert_eq!(
                price(cut - 1).precision == price(cut).precision,
                before == after
            );
        }
        let launch = 1788393600000;
        assert!(resolve_rule("gpt-6-astra", launch - 1).is_none());
        assert_eq!(
            resolve_rule("gpt-6-astra", launch).unwrap().rule_id,
            "gpt-6-astra-standard-2026-09-03-v1"
        );
    }
    #[test]
    fn revisions_have_unique_ids_and_half_open_intervals() {
        for (i, r) in RULES.iter().enumerate() {
            assert!(RULES[..i].iter().all(|old| old.rule_id != r.rule_id));
            assert_eq!(
                resolve_rule(r.model, r.effective_from_ms).unwrap().rule_id,
                r.rule_id
            );
            if let Some(end) = r.effective_until_ms {
                assert_eq!(resolve_rule(r.model, end - 1).unwrap().rule_id, r.rule_id);
                assert_ne!(
                    resolve_rule(r.model, end).map(|x| x.rule_id),
                    Some(r.rule_id)
                );
            }
        }
    }
    #[test]
    fn long_context_requires_request_evidence() {
        let price = |tokens, evidence| estimate_usage_cost("gpt-5.6-sol", 0, &tokens, evidence);
        let at = vector(270_000, 1000, 1000, 2);
        assert_eq!(price(at, false), price(at, true));
        assert_eq!(price(at, false).unwrap().cost_micro_usd, 1_356_810);
        let above = vector(270_001, 1000, 1000, 2);
        assert_eq!(
            price(above, false),
            Err(unpriced(
                UnpricedReason::MissingSingleRequestEvidenceForLongContext
            ))
        );
        let exact = price(above, true).unwrap();
        assert_eq!(
            (exact.cost_micro_usd, exact.cache_savings_micro_usd),
            (2_713_600, 9000)
        );
        assert!(estimate_usage_cost("gpt-5.4", 0, &above, false).is_ok());
    }
    #[test]
    fn rounding_occurs_after_summing_components() {
        let estimate = |t| estimate_usage_cost("gpt-5.4-mini", 0, &t, true).unwrap();
        assert_eq!(estimate(vector(1, 0, 1, 0)).cost_micro_usd, 2);
        assert_eq!(estimate(vector(0, 6, 0, 0)).cost_micro_usd, 0);
        assert_eq!(estimate(vector(0, 7, 0, 0)).cost_micro_usd, 1);
        assert_eq!(estimate(vector(2, 0, 0, 0)).cost_usd(), 0.000002);
        let huge = vector(0, 0, 0, u64::MAX);
        assert_eq!(
            estimate_usage_cost("gpt-5.4", 0, &huge, true),
            Err(unpriced(UnpricedReason::InvalidTokenCount))
        );
    }
    #[test]
    fn unknown_models_and_invalid_counts() {
        for model in ["", "gpt-4o-unknown", "custom-gpt-5.4", "codex"] {
            assert_eq!(
                estimate_usage_cost(model, 0, &TokenVector::default(), true),
                Err(unpriced(UnpricedReason::UnknownModel))
            );
        }
        let mut t = vector(1, 0, 0, 0);
        t.reasoning_output_tokens = 1;
        assert_eq!(
            estimate_usage_cost("gpt-5.4", 0, &t, true),
            Err(unpriced(UnpricedReason::InvalidTokenCount))
        );
        assert_eq!(
            resolve_rule("GPT-4o-2024-08-06", 0).unwrap().model,
            "gpt-4o"
        );
    }
    #[test]
    fn token_dimensions_and_display() {
        let mut t = vector(3, 1, 2, 5);
        t.reasoning_output_tokens = 3;
        assert_eq!(t.total_tokens(), 11);
        assert_eq!(t.cache_hit_ratio(), Some(0.25));
        assert_eq!(vector(0, 0, 5, 0).cache_hit_ratio(), None);
        assert_eq!(normalize_codex_model("  "), "Unknown (codex)");
        assert_eq!(normalize_codex_model("gpt-5.4-mini"), "GPT-5.4-MINI");
        assert_eq!(normalize_codex_model("Custom-Model"), "Custom-Model");
        assert_eq!(
            serde_json::to_string(&ProviderId::Antigravity).unwrap(),
            r#""antigravity""#
        );
    }
    #[test]
    fn repricing_clears_stale_costs_and_updates_coverage() {
        let mut e = UsageEntry {
            raw_model: "gpt-5.6-sol".into(),
            display_model: "GPT-5.6-SOL".into(),
            request_id: None,
            identity_key: "k".into(),
            identity_origin: "local".into(),
            identity_aliases: vec![],
            timestamp_ms: 0,
            provider: ProviderId::Codex,
            tokens: vector(1, 0, 0, 0),
            cost_micro_usd: None,
            cache_savings_micro_usd: None,
            price_rule_id: None,
            pricing_precision: unpriced(UnpricedReason::UnknownModel),
            single_request_evidence: true,
        };
        e.reprice();
        let exact = UsageMetrics::from_entry(&e).unwrap();
        e.tokens = vector(272_001, 0, 0, 0);
        e.single_request_evidence = false;
        e.reprice();
        assert_eq!(
            (
                e.cost_micro_usd,
                e.cache_savings_micro_usd,
                e.price_rule_id.as_ref()
            ),
            (None, None, None)
        );
        let unknown = UsageMetrics::from_entry(&e).unwrap();
        let both = exact.checked_add(&unknown).unwrap();
        assert_eq!(both.priced_token_coverage_ratio(), Some(1.0 / 272002.0));
        assert_eq!(
            (
                both.priced_request_count,
                both.unpriced_request_count,
                both.cost_micro_usd
            ),
            (1, 1, 5)
        );
        assert_eq!(both.checked_sub(&unknown), Some(exact));
        assert!(exact.checked_sub(&both).is_none());
        assert!(UsageMetrics {
            request_count: u64::MAX,
            ..exact
        }
        .checked_add(&exact)
        .is_none());
        assert_eq!(UsageMetrics::default().priced_token_coverage_ratio(), None);
    }

    fn observation() -> QuotaObservation {
        QuotaObservation {
            provider: ProviderId::Codex,
            scope_id: "s".into(),
            account_confirmed: false,
            target_id: "p".into(),
            target_label: "Primary".into(),
            period_kind: QuotaPeriodKind::FiveHour,
            used_pct: Some(95.0),
            resets_at_ms: Some(100),
            event_time_ms: None,
            event_time_trusted: false,
            ingested_at_ms: 2,
            source_kind: QuotaSourceKind::LocalLogSession,
        }
    }
    #[test]
    fn quota_expiry_stops_alerts() {
        let obs = observation();
        assert_eq!(
            obs.window_state(99),
            QuotaWindowState::Active {
                used_pct: 95.,
                remaining_pct: 5.,
                resets_in_ms: Some(1)
            }
        );
        assert!(should_alert_low_quota(&obs, 5., 99));
        for now in [100, 101] {
            assert_eq!(
                obs.window_state(now),
                QuotaWindowState::AwaitingNewActivity {
                    last_used_pct: Some(95.),
                    expired_at_ms: 100
                }
            );
            assert!(!should_alert_low_quota(&obs, 10., now));
        }
    }
    #[test]
    fn missing_and_invalid_percentages() {
        for used_pct in [None, Some(f64::NAN), Some(-1.), Some(101.)] {
            let obs = QuotaObservation {
                used_pct,
                ..observation()
            };
            assert_eq!(obs.window_state(50), QuotaWindowState::NoData);
            assert!(!should_alert_low_quota(&obs, 100., 50));
        }
        for minutes in [None, Some(301)] {
            assert_eq!(
                QuotaPeriodKind::from(minutes),
                QuotaPeriodKind::Unknown(minutes)
            );
        }
        assert_eq!(QuotaPeriodKind::from(Some(10080)), QuotaPeriodKind::Weekly);
        assert_eq!(QuotaPeriodKind::from(Some(300)), QuotaPeriodKind::FiveHour);
        assert_eq!(QuotaPeriodKind::FiveHour.duration_minutes(), Some(300));
        assert_eq!(QuotaPeriodKind::Weekly.duration_minutes(), Some(10080));
        assert_eq!(QuotaPeriodKind::Unknown(Some(43200)).duration_minutes(), Some(43200));
        assert_eq!(QuotaPeriodKind::Unknown(None).duration_minutes(), None);
        assert_eq!(QuotaPeriodKind::FiveHour.short_tag().as_deref(), Some("5h"));
        assert_eq!(QuotaPeriodKind::Weekly.short_tag().as_deref(), Some("7d"));
        assert_eq!(QuotaPeriodKind::Unknown(Some(43200)).short_tag().as_deref(), Some("30d"));
        assert_eq!(QuotaPeriodKind::Unknown(Some(1440)).short_tag().as_deref(), Some("1d"));
        assert_eq!(QuotaPeriodKind::Unknown(Some(120)).short_tag().as_deref(), Some("2h"));
        assert_eq!(QuotaPeriodKind::Unknown(Some(45)).short_tag().as_deref(), Some("45m"));
        assert_eq!(QuotaPeriodKind::Unknown(Some(0)).short_tag(), None);
        assert_eq!(QuotaPeriodKind::Unknown(None).short_tag(), None);
    }
    #[test]
    fn credit_states_round_trip_exact_text() {
        for state in [
            CreditState::Unknown,
            CreditState::None,
            CreditState::Unlimited,
            CreditState::Limited { balance_text: None },
            CreditState::Limited {
                balance_text: Some("000.0100000000000000000001".into()),
            },
        ] {
            let json = serde_json::to_string(&state).unwrap();
            assert_eq!(serde_json::from_str::<CreditState>(&json).unwrap(), state);
        }
    }
    fn query() -> UsageQueryRequest {
        UsageQueryRequest {
            protocol_version: 1,
            from_ms: 0,
            to_ms: 1,
            granularity: QueryGranularity::Hour,
            limit: 200,
            offset: 0,
        }
    }
    #[test]
    fn query_bounds_and_wire_contract() {
        assert!(query().validate().is_ok());
        for q in [
            UsageQueryRequest {
                limit: 201,
                ..query()
            },
            UsageQueryRequest {
                limit: 0,
                ..query()
            },
            UsageQueryRequest {
                protocol_version: 2,
                ..query()
            },
            UsageQueryRequest {
                to_ms: 0,
                ..query()
            },
            UsageQueryRequest {
                from_ms: i64::MIN,
                to_ms: i64::MAX,
                ..query()
            },
            UsageQueryRequest {
                offset: u32::MAX,
                ..query()
            },
        ] {
            assert!(q.validate().is_err());
        }
        for g in [
            QueryGranularity::Hour,
            QueryGranularity::Day,
            QueryGranularity::Month,
        ] {
            let mut q = UsageQueryRequest {
                granularity: g,
                to_ms: g.max_span_ms(),
                ..query()
            };
            assert!(q.validate().is_ok());
            q.to_ms += 1;
            assert_eq!(q.validate(), Err(QueryError::TimeRange));
        }
        for (field, value) in [
            ("granularity", serde_json::json!("Second")),
            ("protocol_version", serde_json::json!(2)),
            ("extra", serde_json::json!(true)),
        ] {
            let mut wire = serde_json::to_value(query()).unwrap();
            wire[field] = value;
            assert!(serde_json::from_value::<UsageQueryRequest>(wire).is_err());
        }
    }
    #[test]
    fn response_rejects_overlap_and_invalid_pagination() {
        let row = AggregateDto {
            from_ms: 0,
            to_ms: 1,
            coverage: Coverage::Partial,
            metrics: UsageMetrics::default(),
        };
        let mut page = UsageQueryResponse {
            protocol_version: 1,
            request: query(),
            available_granularity: QueryGranularity::Day,
            coverage: Coverage::Partial,
            rows: vec![row.clone()],
            next_offset: None,
        };
        assert!(page.validate().is_ok());
        page.next_offset = Some(0);
        assert_eq!(page.validate(), Err(QueryError::Page));
        page.next_offset = None;
        page.rows.push(row);
        assert_eq!(page.validate(), Err(QueryError::BucketOrder));
    }
    #[test]
    fn config_clamps_both_ends() {
        let mut c = AppConfig::default();
        assert!(c.antigravity.enabled);
        assert!(!c.auto_update);
        assert!(!c.refresh_pricing_on_startup);
        assert_eq!(c.taskbar_position, TaskbarPosition::Right);
        assert_eq!(c.antigravity.poll_interval_secs, 90);
        for (n, expected) in [(0, (30, 60, 0, 1)), (u32::MAX, (100, 300, 100, 1440))] {
            c.overlay_opacity_pct = n;
            c.antigravity.poll_interval_secs = n;
            c.low_quota_threshold_pct = n;
            c.cooldown_minutes = n;
            let fixed = c.clone().sanitized();
            assert_eq!(
                (
                    fixed.overlay_opacity_pct,
                    fixed.antigravity.poll_interval_secs,
                    fixed.low_quota_threshold_pct,
                    fixed.cooldown_minutes
                ),
                expected
            );
            assert_eq!(fixed.clone().sanitized(), fixed);
        }
    }

    #[test]
    fn hydrogen_variants_use_the_same_rates_with_and_without_a_catalog() {
        let catalog = PricingCatalog {
            rules: vec![DynamicPriceRule {
                rule_id: "openrouter:google/gemini-4-hydrogen:a083ae64".into(),
                catalog_id: "google/gemini-4-hydrogen".into(),
                model: "gemini-4-hydrogen".into(),
                rates: PriceRatesPico {
                    input: 1_500_000,
                    output: 7_500_000,
                    cache_write: Some(83_333),
                    cache_read: Some(75_000),
                },
                overrides: vec![],
            }],
            ..PricingCatalog::default()
        };
        let mut tokens = vector(500_000, 300_000, 200_000, 20_000);
        tokens.reasoning_output_tokens = 8_000;
        for suffix in [
            "",
            "-tiered",
            "-tiered-low",
            "-tiered-medium",
            "-tiered-high",
            "-tiered-xhigh",
            "-tiered-minimal",
            "-thinking",
            "-thinking-tiered",
            "-low-thinking-tiered",
            "-20261204-thinking-high-tiered",
            "-tiered-2026-12-04-minimal",
            "-thinking-high-2026-12-04",
            "-medium-tiered-20261204",
        ] {
            let raw = format!(" GOOGLE/GEMINI-4-HYDROGEN{suffix} ");
            for (source, rule_id) in [
                (None, "gemini-4-hydrogen-v1"),
                (Some(&catalog), catalog.rules[0].rule_id.as_str()),
            ] {
                let estimate =
                    estimate_usage_cost_with_catalog(&raw, 0, &tokens, false, source).unwrap();
                assert_eq!(estimate.cost_micro_usd, 939_167, "{raw}");
                assert_eq!(estimate.cache_savings_micro_usd, 427_500, "{raw}");
                assert_eq!(
                    estimate.precision,
                    PricingPrecision::Exact {
                        rule_id: rule_id.into()
                    }
                );
            }
        }
        for source in [None, Some(&catalog)] {
            let cost = estimate_usage_cost_with_catalog(
                "gemini-4-hydrogen-tiered-high",
                0,
                &vector(0, 0, 1_000_000, 0),
                false,
                source,
            )
            .unwrap();
            assert_eq!(cost.cost_micro_usd, 83_333);
            for raw in [
                "gemini-4-hydrogen-preview-high",
                "other/gemini-4-hydrogen-low",
            ] {
                assert_eq!(
                    estimate_usage_cost_with_catalog(raw, 0, &tokens, true, source),
                    Err(unpriced(UnpricedReason::UnknownModel))
                );
            }
        }
    }

    #[test]
    fn catalog_prefers_the_most_specific_snapshot_and_variant() {
        let variants = [
            "gemini-4-hydrogen",
            "gemini-4-hydrogen-tiered",
            "gemini-4-hydrogen-tiered-high",
            "gemini-4-hydrogen-tiered-high-2026-12-04",
        ];
        let catalog = PricingCatalog {
            rules: variants
                .iter()
                .enumerate()
                .map(|(i, &model)| DynamicPriceRule {
                    rule_id: model.into(),
                    catalog_id: format!("google/{model}"),
                    model: model.into(),
                    rates: PriceRatesPico {
                        input: (i as u64 + 1) * 1_000_000,
                        output: 0,
                        cache_read: None,
                        cache_write: None,
                    },
                    overrides: vec![],
                })
                .collect(),
            ..PricingCatalog::default()
        };
        for (raw, expected) in [
            (variants[3], 3),
            ("gemini-4-hydrogen-tiered-high-2026-12-04-thinking", 3),
            ("google/gemini-4-hydrogen-tiered-high-20261205", 2),
            ("gemini-4-hydrogen-tiered-xhigh", 1),
            ("gemini-4-hydrogen-high", 0),
        ] {
            assert_eq!(catalog.resolve(raw).unwrap().model, variants[expected]);
            let cost =
                estimate_usage_cost_with_catalog(raw, 0, &vector(1, 0, 0, 0), true, Some(&catalog))
                    .unwrap();
            assert_eq!(cost.cost_micro_usd, expected as i64 + 1);
        }
        for (raw, expected) in [
            (
                "openai/gpt-5.1-codex-max-thinking-20261204-xhigh",
                "gpt-5.1-codex",
            ),
            ("gpt-5.1-codex-mini-minimal-tiered", "gpt-5.1-codex-mini"),
            ("gpt-5.6-tiered-low", "gpt-5.6-sol"),
        ] {
            assert_eq!(resolve_rule(raw, 0).unwrap().model, expected);
        }
    }

    #[test]
    fn dynamic_catalog_parses_decimals_matches_models_and_tiers() {
        assert_eq!(parse_usd_per_token_pico("0"), Some(0));
        assert_eq!(parse_usd_per_token_pico("0.000003"), Some(3_000_000));
        assert_eq!(parse_usd_per_token_pico("0.000000075"), Some(75_000));
        assert_eq!(
            parse_usd_per_token_pico("0.0000000833333333333333"),
            Some(83_333)
        );
        assert_eq!(parse_usd_per_token_pico("1.5e-7"), Some(150_000));
        assert_eq!(parse_usd_per_token_pico("-0.000001"), None);
        assert_eq!(parse_usd_per_token_pico("not-a-number"), None);

        let catalog = PricingCatalog {
            source: "openrouter".into(),
            fetched_at_ms: 1_796_000_000_000,
            content_hash: "abc".into(),
            rules: vec![
                DynamicPriceRule {
                    rule_id: "openrouter:openai/gpt-6.2-astra:v1".into(),
                    catalog_id: "openai/gpt-6.2-astra".into(),
                    model: "gpt-6.2-astra".into(),
                    rates: PriceRatesPico {
                        input: 8_000_000,
                        output: 40_000_000,
                        cache_write: Some(10_000_000),
                        cache_read: Some(400_000),
                    },
                    overrides: vec![PriceTierOverride {
                        min_prompt_tokens: 272_000,
                        rates: PriceRatesPico {
                            input: 16_000_000,
                            output: 60_000_000,
                            cache_write: Some(20_000_000),
                            cache_read: Some(800_000),
                        },
                    }],
                },
                DynamicPriceRule {
                    rule_id: "openrouter:google/gemini-4-neon:v1".into(),
                    catalog_id: "google/gemini-4-neon".into(),
                    model: "gemini-4-neon".into(),
                    rates: PriceRatesPico {
                        input: 3_000_000,
                        output: 15_000_000,
                        cache_write: Some(83_333),
                        cache_read: Some(150_000),
                    },
                    overrides: vec![],
                },
                DynamicPriceRule {
                    rule_id: "openrouter:anthropic/claude-opus-5.5:v1".into(),
                    catalog_id: "anthropic/claude-opus-5.5".into(),
                    model: "claude-opus-5.5".into(),
                    rates: PriceRatesPico {
                        input: 5_000_000,
                        output: 25_000_000,
                        cache_write: Some(6_250_000),
                        cache_read: Some(500_000),
                    },
                    overrides: vec![],
                },
            ],
        };

        // Effort suffix and hyphen-to-dot resolution
        let neon = estimate_usage_cost_with_catalog(
            "gemini-4-neon-high",
            1_796_000_000_000,
            &vector(1_000, 1_000, 0, 1_000),
            true,
            Some(&catalog),
        )
        .unwrap();
        // 1000*3 + 1000*0.15 + 1000*15 = 3000 + 150 + 15000 = 18150 micro-USD
        assert_eq!(neon.cost_micro_usd, 18_150);
        // Savings: (3 - 0.15) * 1000 = 2850 micro-USD
        assert_eq!(neon.cache_savings_micro_usd, 2_850);

        let opus = estimate_usage_cost_with_catalog(
            "claude-opus-5-5-high",
            1_796_000_000_000,
            &vector(1_000, 0, 0, 0),
            true,
            Some(&catalog),
        )
        .unwrap();
        assert_eq!(opus.cost_micro_usd, 5_000);

        let mut with_effort = catalog.clone();
        with_effort.rules.push(DynamicPriceRule {
            model: "claude-opus-5.5-high".into(),
            catalog_id: "anthropic/claude-opus-5.5-high".into(),
            rule_id: "opus-high".into(),
            ..catalog.resolve("claude-opus-5.5").unwrap().clone()
        });
        assert_eq!(
            with_effort.resolve("anthropic/claude-opus-5-5-high-thinking").unwrap().rule_id,
            "opus-high"
        );

        // Tier boundary check (below vs at threshold + missing evidence)
        let below = vector(271_999, 0, 0, 100);
        let at = vector(272_000, 0, 0, 100);
        assert_eq!(
            estimate_usage_cost_with_catalog("gpt-6.2-astra", 0, &below, false, Some(&catalog))
                .unwrap()
                .cost_micro_usd,
            2_179_992
        );
        assert_eq!(
            estimate_usage_cost_with_catalog("gpt-6.2-astra", 0, &at, false, Some(&catalog)),
            Err(unpriced(
                UnpricedReason::MissingSingleRequestEvidenceForLongContext
            ))
        );
        assert_eq!(
            estimate_usage_cost_with_catalog("gpt-6.2-astra", 0, &at, true, Some(&catalog))
                .unwrap()
                .cost_micro_usd,
            4_358_000
        );

        // Historical bounded static rule (pre-price-cut) stays preserved
        let pre_cut = estimate_usage_cost_with_catalog(
            "gpt-5.6-terra",
            1785369600000 - 1,
            &vector(10, 0, 0, 0),
            true,
            Some(&catalog),
        )
        .unwrap();
        assert_eq!(pre_cut.cost_micro_usd, 25);
    }
}

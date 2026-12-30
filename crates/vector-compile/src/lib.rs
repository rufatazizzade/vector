//! Compiler translating recorded Vector traces into clean Playwright TypeScript `.spec.ts` files.

pub mod compiler;
pub mod error;
pub mod options;

pub use compiler::{
    compile_trace, escape_ts_regex, escape_ts_string, format_ts_value, select_locator,
};
pub use error::CompileError;
pub use options::CompileOptions;

#[cfg(test)]
mod dsl_tests {
    use super::*;
    use vector_dom::PlaywrightLocator;
    use vector_trace::{
        StepOutcome, TraceAssertion, TraceDocument, TraceHeader, TraceOperation, TraceStep,
    };

    #[test]
    fn compiles_env_var_placeholders_and_executable_assertions() {
        let mut doc = TraceDocument::new(TraceHeader::new("Auth Flow"));
        doc.push_step(TraceStep::new(
            0,
            TraceOperation::Navigate {
                url: "${BASE_URL}".to_string(),
            },
            "about:blank",
            "https://app.example.com",
            StepOutcome::Passed,
        ));
        doc.push_step(
            TraceStep::new(
                1,
                TraceOperation::Fill {
                    value: "${TEST_EMAIL}".to_string(),
                },
                "https://app.example.com",
                "https://app.example.com",
                StepOutcome::Passed,
            )
            .with_locators(vec![PlaywrightLocator::Label {
                text: "Email".to_string(),
                exact: true,
            }]),
        );
        doc.push_step(TraceStep::new(
            2,
            TraceOperation::Assert {
                assertion: TraceAssertion::NoConsoleErrors,
            },
            "https://app.example.com",
            "https://app.example.com",
            StepOutcome::Passed,
        ));
        doc.push_step(TraceStep::new(
            3,
            TraceOperation::Assert {
                assertion: TraceAssertion::NoFailedRequests,
            },
            "https://app.example.com",
            "https://app.example.com",
            StepOutcome::Passed,
        ));

        let ts = compile_trace(&doc, &CompileOptions::default()).unwrap_or_default();
        assert!(ts.contains("await page.goto(process.env.BASE_URL ?? '');"));
        assert!(ts.contains(".fill(process.env.TEST_EMAIL ?? '');"));
        assert!(ts.contains("const consoleErrors: string[] = [];"));
        assert!(ts.contains("const failedResponses: string[] = [];"));
        assert!(ts.contains("expect(consoleErrors, 'no console errors').toEqual([]);"));
        assert!(ts.contains("expect(failedResponses, 'no failed HTTP responses').toEqual([]);"));
        assert_eq!(format_ts_value("${not-valid}"), "'${not-valid}'");
        assert_eq!(format_ts_value("hello"), "'hello'");
    }
}

#[cfg(test)]
mod tests {
    use vector_dom::PlaywrightLocator;
    use vector_trace::{
        StepOutcome, TraceAssertion, TraceDocument, TraceHeader, TraceOperation, TraceStep,
    };

    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn checkout_trace() -> TraceDocument {
        let header = TraceHeader::new("Checkout Flow")
            .with_goal("Complete order for demo item")
            .with_start_url("https://shop.example.com/cart");

        let mut doc = TraceDocument::new(header);

        doc.push_step(TraceStep::new(
            0,
            TraceOperation::Navigate {
                url: "https://shop.example.com/cart".to_string(),
            },
            "about:blank",
            "https://shop.example.com/cart",
            StepOutcome::Passed,
        ));

        doc.push_step(
            TraceStep::new(
                1,
                TraceOperation::Click { button: None },
                "https://shop.example.com/cart",
                "https://shop.example.com/checkout",
                StepOutcome::Passed,
            )
            .with_locators(vec![
                PlaywrightLocator::Role {
                    role: "button".to_string(),
                    name: Some("Proceed to Checkout".to_string()),
                    exact: true,
                },
                PlaywrightLocator::TestId {
                    test_id: "checkout-btn".to_string(),
                },
            ]),
        );

        doc.push_step(
            TraceStep::new(
                2,
                TraceOperation::Fill {
                    value: "buyer@example.com".to_string(),
                },
                "https://shop.example.com/checkout",
                "https://shop.example.com/checkout",
                StepOutcome::Passed,
            )
            .with_locators(vec![
                PlaywrightLocator::Label {
                    text: "Email".to_string(),
                    exact: true,
                },
                PlaywrightLocator::TestId {
                    test_id: "email-input".to_string(),
                },
            ]),
        );

        doc.push_step(
            TraceStep::new(
                3,
                TraceOperation::Type {
                    text: "4242".to_string(),
                    clear_first: true,
                },
                "https://shop.example.com/checkout",
                "https://shop.example.com/checkout",
                StepOutcome::Passed,
            )
            .with_locators(vec![PlaywrightLocator::Placeholder {
                text: "Card last 4".to_string(),
                exact: true,
            }]),
        );

        doc.push_step(
            TraceStep::new(
                4,
                TraceOperation::Select {
                    values: vec!["express".to_string()],
                },
                "https://shop.example.com/checkout",
                "https://shop.example.com/checkout",
                StepOutcome::Passed,
            )
            .with_locators(vec![PlaywrightLocator::Label {
                text: "Shipping".to_string(),
                exact: true,
            }]),
        );

        doc.push_step(
            TraceStep::new(
                5,
                TraceOperation::Check,
                "https://shop.example.com/checkout",
                "https://shop.example.com/checkout",
                StepOutcome::Passed,
            )
            .with_locators(vec![PlaywrightLocator::Label {
                text: "Accept Terms".to_string(),
                exact: true,
            }]),
        );

        doc.push_step(
            TraceStep::new(
                6,
                TraceOperation::Hover,
                "https://shop.example.com/checkout",
                "https://shop.example.com/checkout",
                StepOutcome::Passed,
            )
            .with_locators(vec![PlaywrightLocator::Text {
                text: "Order Summary".to_string(),
                exact: false,
            }]),
        );

        doc.push_step(TraceStep::new(
            7,
            TraceOperation::Scroll {
                delta_x: 0,
                delta_y: 450,
            },
            "https://shop.example.com/checkout",
            "https://shop.example.com/checkout",
            StepOutcome::Passed,
        ));

        doc.push_step(
            TraceStep::new(
                8,
                TraceOperation::Click {
                    button: Some("left".to_string()),
                },
                "https://shop.example.com/checkout",
                "https://shop.example.com/confirmation",
                StepOutcome::Healed {
                    strategy: "fallback_locator:1".to_string(),
                    original_error: "strict mode violation\non line 1".to_string(),
                },
            )
            .with_locators(vec![
                PlaywrightLocator::Role {
                    role: "button".to_string(),
                    name: Some("Place Order".to_string()),
                    exact: true,
                },
                PlaywrightLocator::TestId {
                    test_id: "place-order".to_string(),
                },
            ]),
        );

        doc.push_step(TraceStep::new(
            9,
            TraceOperation::Press {
                key: "Escape".to_string(),
            },
            "https://shop.example.com/confirmation",
            "https://shop.example.com/confirmation",
            StepOutcome::Passed,
        ));

        doc.push_step(TraceStep::new(
            10,
            TraceOperation::Assert {
                assertion: TraceAssertion::UrlContains {
                    substring: "/confirmation?ok=1".to_string(),
                },
            },
            "https://shop.example.com/confirmation",
            "https://shop.example.com/confirmation",
            StepOutcome::Passed,
        ));

        doc.push_step(TraceStep::new(
            11,
            TraceOperation::Assert {
                assertion: TraceAssertion::TextVisible {
                    text: "Thank you for your order!".to_string(),
                },
            },
            "https://shop.example.com/confirmation",
            "https://shop.example.com/confirmation",
            StepOutcome::Passed,
        ));

        doc.push_step(TraceStep::new(
            12,
            TraceOperation::Assert {
                assertion: TraceAssertion::ElementVisible {
                    locator: PlaywrightLocator::TestId {
                        test_id: "order-receipt".to_string(),
                    },
                },
            },
            "https://shop.example.com/confirmation",
            "https://shop.example.com/confirmation",
            StepOutcome::Passed,
        ));

        doc
    }

    #[test]
    fn compiles_complete_checkout_flow() -> TestResult {
        let trace = checkout_trace();
        let options = CompileOptions::default().with_test_title("completes checkout flow");
        let spec = compile_trace(&trace, &options)?;

        let expected = format!(
            "\
import {{ test, expect }} from '@playwright/test';

// Generated by Vector from trace: Checkout Flow
// Goal: Complete order for demo item
// Start URL: https://shop.example.com/cart
// Trace ID: {}
test('completes checkout flow', async ({{ page }}) => {{
  await page.goto('https://shop.example.com/cart');
  await page.getByRole('button', {{ name: 'Proceed to Checkout', exact: true }}).click();
  await expect(page).toHaveURL(/https:\\/\\/shop\\.example\\.com\\/checkout/);
  await page.getByLabel('Email', {{ exact: true }}).fill('buyer@example.com');
  await page.getByPlaceholder('Card last 4', {{ exact: true }}).clear();
  await page.getByPlaceholder('Card last 4', {{ exact: true }}).pressSequentially('4242');
  await page.getByLabel('Shipping', {{ exact: true }}).selectOption('express');
  await page.getByLabel('Accept Terms', {{ exact: true }}).check();
  await page.getByText('Order Summary').hover();
  await page.mouse.wheel(0, 450);
  // NOTE: Step 8 was healed using fallback_locator:1 (original error: strict mode violation on line 1)
  await page.getByRole('button', {{ name: 'Place Order', exact: true }}).click();
  await expect(page).toHaveURL(/https:\\/\\/shop\\.example\\.com\\/confirmation/);
  await page.keyboard.press('Escape');
  await expect(page).toHaveURL(/\\/confirmation\\?ok=1/);
  await expect(page.getByText('Thank you for your order!')).toBeVisible();
  await expect(page.getByTestId('order-receipt')).toBeVisible();
}});
",
            trace.header.trace_id
        );

        assert_eq!(spec, expected);
        Ok(())
    }

    #[test]
    fn prefer_testid_selects_testid_when_available_and_falls_back_otherwise() -> TestResult {
        let trace = checkout_trace();
        let options = CompileOptions::default()
            .with_prefer_testid(true)
            .with_comments(false);
        let spec = compile_trace(&trace, &options)?;

        // Elements with TestId use getByTestId.
        assert!(spec.contains("await page.getByTestId('checkout-btn').click();"));
        assert!(spec.contains("await page.getByTestId('email-input').fill('buyer@example.com');"));
        assert!(spec.contains("await page.getByTestId('place-order').click();"));

        // Elements without TestId fall back to best ranked locator.
        assert!(spec.contains(
            "await page.getByLabel('Shipping', { exact: true }).selectOption('express');"
        ));
        assert!(spec.contains("await page.getByLabel('Accept Terms', { exact: true }).check();"));

        // Header and heal comments are omitted when include_comments is false.
        assert!(!spec.contains("// Generated by Vector"));
        assert!(!spec.contains("// NOTE: Step 8 was healed"));
        Ok(())
    }

    #[test]
    fn escapes_special_characters_in_strings_and_regexes() -> TestResult {
        assert_eq!(
            escape_ts_string("it's a \\path\nwith\t\"quotes\"\r\0\u{2028}\u{2029}"),
            "it\\'s a \\\\path\\nwith\\t\"quotes\"\\r\\0\\u2028\\u2029"
        );
        assert_eq!(
            escape_ts_regex("/a.b*c+d?e^f$g(h)i[j]k{l}m|n\\o"),
            "\\/a\\.b\\*c\\+d\\?e\\^f\\$g\\(h\\)i\\[j\\]k\\{l\\}m\\|n\\\\o"
        );

        let header = TraceHeader::new("O'Brien's \"special\" test\nline2");
        let mut doc = TraceDocument::new(header);
        doc.push_step(
            TraceStep::new(
                0,
                TraceOperation::Fill {
                    value: "line1\nO'Reilly\\docs".to_string(),
                },
                "https://example.com",
                "https://example.com",
                StepOutcome::Passed,
            )
            .with_locators(vec![PlaywrightLocator::Label {
                text: "User's note".to_string(),
                exact: true,
            }]),
        );
        doc.push_step(TraceStep::new(
            1,
            TraceOperation::Assert {
                assertion: TraceAssertion::UrlContains {
                    substring: "/search?q=a+b.(c)$".to_string(),
                },
            },
            "https://example.com",
            "https://example.com",
            StepOutcome::Passed,
        ));

        let spec = compile_trace(&doc, &CompileOptions::default())?;
        assert!(
            spec.contains("test('O\\'Brien\\'s \"special\" test\\nline2', async ({ page }) => {")
        );
        assert!(
            spec.contains("// Generated by Vector from trace: O'Brien's \"special\" test line2")
        );
        assert!(spec.contains(
            "await page.getByLabel('User\\'s note', { exact: true }).fill('line1\\nO\\'Reilly\\\\docs');"
        ));
        assert!(spec.contains("await expect(page).toHaveURL(/\\/search\\?q=a\\+b\\.\\(c\\)\\$/);"));
        Ok(())
    }

    #[test]
    fn supports_soft_assertions_and_extra_operations() -> TestResult {
        let mut doc = TraceDocument::new(TraceHeader::new("Extra Ops"));
        doc.push_step(
            TraceStep::new(
                0,
                TraceOperation::Click {
                    button: Some("right".to_string()),
                },
                "https://example.com",
                "https://example.com",
                StepOutcome::Passed,
            )
            .with_locators(vec![PlaywrightLocator::Css {
                selector: "#menu".to_string(),
            }]),
        );
        doc.push_step(
            TraceStep::new(
                1,
                TraceOperation::Select {
                    values: vec!["a".to_string(), "b".to_string()],
                },
                "https://example.com",
                "https://example.com",
                StepOutcome::Passed,
            )
            .with_locators(vec![PlaywrightLocator::Css {
                selector: "#multi".to_string(),
            }]),
        );
        doc.push_step(
            TraceStep::new(
                2,
                TraceOperation::Uncheck,
                "https://example.com",
                "https://example.com",
                StepOutcome::Passed,
            )
            .with_locators(vec![PlaywrightLocator::Css {
                selector: "#flag".to_string(),
            }]),
        );
        doc.push_step(
            TraceStep::new(
                3,
                TraceOperation::Press {
                    key: "Enter".to_string(),
                },
                "https://example.com",
                "https://example.com",
                StepOutcome::Passed,
            )
            .with_locators(vec![PlaywrightLocator::Css {
                selector: "#search".to_string(),
            }]),
        );
        doc.push_step(TraceStep::new(
            4,
            TraceOperation::WaitFor {
                condition: "network_idle".to_string(),
                timeout_ms: Some(3000),
            },
            "https://example.com",
            "https://example.com",
            StepOutcome::Passed,
        ));
        doc.push_step(TraceStep::new(
            5,
            TraceOperation::Assert {
                assertion: TraceAssertion::UrlEquals {
                    url: "https://example.com/done".to_string(),
                },
            },
            "https://example.com",
            "https://example.com/done",
            StepOutcome::Passed,
        ));
        doc.push_step(TraceStep::new(
            6,
            TraceOperation::Assert {
                assertion: TraceAssertion::ElementHidden {
                    locator: PlaywrightLocator::Css {
                        selector: ".spinner".to_string(),
                    },
                },
            },
            "https://example.com/done",
            "https://example.com/done",
            StepOutcome::Passed,
        ));
        doc.push_step(TraceStep::new(
            7,
            TraceOperation::Assert {
                assertion: TraceAssertion::ElementValueEquals {
                    locator: PlaywrightLocator::Css {
                        selector: "#email".to_string(),
                    },
                    expected: "a@b.com".to_string(),
                },
            },
            "https://example.com/done",
            "https://example.com/done",
            StepOutcome::Passed,
        ));
        doc.push_step(TraceStep::new(
            8,
            TraceOperation::Assert {
                assertion: TraceAssertion::ElementChecked {
                    locator: PlaywrightLocator::Css {
                        selector: "#opt".to_string(),
                    },
                    expected: false,
                },
            },
            "https://example.com/done",
            "https://example.com/done",
            StepOutcome::Passed,
        ));

        let spec = compile_trace(&doc, &CompileOptions::default().with_soft_assertions(true))?;
        assert!(spec.contains("await page.locator('#menu').click({ button: 'right' });"));
        assert!(spec.contains("await page.locator('#multi').selectOption(['a', 'b']);"));
        assert!(spec.contains("await page.locator('#flag').uncheck();"));
        assert!(spec.contains("await page.locator('#search').press('Enter');"));
        assert!(spec.contains("await page.waitForLoadState('networkidle', { timeout: 3000 });"));
        assert!(spec.contains("await expect.soft(page).toHaveURL('https://example.com/done');"));
        assert!(spec.contains("await expect.soft(page.locator('.spinner')).toBeHidden();"));
        assert!(spec.contains("await expect.soft(page.locator('#email')).toHaveValue('a@b.com');"));
        assert!(spec.contains("await expect.soft(page.locator('#opt')).not.toBeChecked();"));
        Ok(())
    }

    #[test]
    fn rejects_empty_trace() {
        let empty = TraceDocument::new(TraceHeader::new("Empty"));
        let err = compile_trace(&empty, &CompileOptions::default());
        assert!(matches!(err, Err(CompileError::EmptyTrace)));
    }

    #[test]
    fn rejects_missing_locator_and_empty_select() {
        let mut doc = TraceDocument::new(TraceHeader::new("Missing Locator"));
        doc.push_step(TraceStep::new(
            0,
            TraceOperation::Click { button: None },
            "https://example.com",
            "https://example.com",
            StepOutcome::Passed,
        ));

        match compile_trace(&doc, &CompileOptions::default()) {
            Err(CompileError::MissingLocator { step_index, action }) => {
                assert_eq!(step_index, 0);
                assert_eq!(action, "click");
            }
            other => panic!("expected MissingLocator, got {other:?}"),
        }

        let mut select_doc = TraceDocument::new(TraceHeader::new("Empty Select"));
        select_doc.push_step(
            TraceStep::new(
                0,
                TraceOperation::Select { values: Vec::new() },
                "https://example.com",
                "https://example.com",
                StepOutcome::Passed,
            )
            .with_locators(vec![PlaywrightLocator::Css {
                selector: "select".to_string(),
            }]),
        );

        assert!(matches!(
            compile_trace(&select_doc, &CompileOptions::default()),
            Err(CompileError::InvalidStep { step_index: 0, .. })
        ));
    }

    #[test]
    fn select_locator_picks_lowest_priority_even_when_unsorted() {
        let locators = vec![
            PlaywrightLocator::Css {
                selector: ".btn".to_string(),
            },
            PlaywrightLocator::TestId {
                test_id: "submit".to_string(),
            },
            PlaywrightLocator::Role {
                role: "button".to_string(),
                name: Some("Submit".to_string()),
                exact: true,
            },
        ];

        assert_eq!(
            select_locator(&locators, false),
            Some(&PlaywrightLocator::Role {
                role: "button".to_string(),
                name: Some("Submit".to_string()),
                exact: true,
            })
        );
        assert_eq!(
            select_locator(&locators, true),
            Some(&PlaywrightLocator::TestId {
                test_id: "submit".to_string(),
            })
        );
        assert_eq!(select_locator(&[], false), None);
    }
}

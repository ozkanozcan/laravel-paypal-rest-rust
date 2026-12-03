//! One or more wiremock tests per PayPal API group.

mod common;

use std::path::Path;

use common::{body_of, created, expect, no_content, ok, query_of, setup};
use laravel_paypal_rest::{
    BillingPlanBuilder, CreateOrderRequest, ExperienceContext, InvoiceMessage, InvoiceSearchFilters,
    MerchantApplication, Money, PaymentSource, PlanPricingUpdate, PurchaseUnitRequest, StoredCredential,
    SubscriptionBuilder,
};
use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

// ------------------------------------------------------------------------------------------
// Orders
// ------------------------------------------------------------------------------------------

#[tokio::test]
async fn orders_create_show_capture_and_trackers() {
    let (server, paypal) = setup().await;

    expect(
        &server,
        "POST",
        "/v2/checkout/orders",
        created(json!({
            "id": "5O190127TN364715T",
            "status": "PAYER_ACTION_REQUIRED",
            "links": [
                { "href": "https://api-m.paypal.com/v2/checkout/orders/5O190127TN364715T", "rel": "self", "method": "GET" },
                { "href": "https://www.paypal.com/checkoutnow?token=5O190127TN364715T", "rel": "payer-action", "method": "GET" }
            ]
        })),
    )
    .await;
    expect(
        &server,
        "POST",
        "/v2/checkout/orders/5O190127TN364715T/capture",
        created(json!({
            "id": "5O190127TN364715T",
            "status": "COMPLETED",
            "purchase_units": [{
                "reference_id": "default",
                "payments": { "captures": [{ "id": "3C679366HH908993F", "status": "COMPLETED", "amount": { "currency_code": "USD", "value": "100.00" } }] }
            }]
        })),
    )
    .await;
    expect(
        &server,
        "GET",
        "/v2/checkout/orders/5O190127TN364715T",
        ok(json!({ "id": "5O190127TN364715T", "status": "APPROVED" })),
    )
    .await;
    expect(&server, "PATCH", "/v2/checkout/orders/5O190127TN364715T", no_content()).await;
    expect(
        &server,
        "PATCH",
        "/v2/checkout/orders/5O190127TN364715T/trackers/T-1",
        no_content(),
    )
    .await;

    let order = CreateOrderRequest::capture()
        .purchase_unit(PurchaseUnitRequest::new(Money::parse("100", "USD").unwrap()).reference_id("default"));
    let created = paypal.create_order(&order).await.unwrap();
    assert_eq!(
        created.approve_link(),
        Some("https://www.paypal.com/checkoutnow?token=5O190127TN364715T")
    );
    assert_eq!(
        body_of(&server, "/v2/checkout/orders").await,
        json!({ "intent": "CAPTURE", "purchase_units": [{ "amount": { "currency_code": "USD", "value": "100.00" }, "reference_id": "default" }] })
    );

    let captured = paypal
        .with_idempotency_key(Some("capture-1"))
        .capture_payment_order("5O190127TN364715T", None)
        .await
        .unwrap();
    assert!(captured.is_completed());
    assert_eq!(captured.capture_id(), Some("3C679366HH908993F"));
    assert_eq!(
        body_of(&server, "/v2/checkout/orders/5O190127TN364715T/capture").await,
        json!({})
    );

    let shown = paypal
        .show_order_details("5O190127TN364715T", &["payment_source"])
        .await
        .unwrap();
    assert_eq!(shown.status.as_deref(), Some("APPROVED"));
    assert_eq!(
        query_of(&server, "/v2/checkout/orders/5O190127TN364715T").await,
        "fields=payment_source"
    );

    paypal
        .update_order(
            "5O190127TN364715T",
            &json!([{ "op": "replace", "path": "/purchase_units/@reference_id=='default'/amount", "value": {} }]),
        )
        .await
        .unwrap();
    paypal
        .cancel_tracking_for_order("5O190127TN364715T", "T-1")
        .await
        .unwrap();
    assert_eq!(
        body_of(&server, "/v2/checkout/orders/5O190127TN364715T/trackers/T-1").await,
        json!([{ "op": "replace", "path": "/status", "value": "CANCELLED" }])
    );

    let requests = server.received_requests().await.unwrap();
    let capture = requests.iter().find(|r| r.url.path().ends_with("/capture")).unwrap();
    assert_eq!(capture.headers.get("paypal-request-id").unwrap(), "capture-1");
}

#[tokio::test]
async fn orders_with_payment_source_filter_experience_context_and_add_request_id() {
    let (server, paypal) = setup().await;

    expect(
        &server,
        "POST",
        "/v2/checkout/orders",
        created(json!({ "id": "O-1", "status": "CREATED" })),
    )
    .await;
    expect(
        &server,
        "POST",
        "/v2/checkout/orders/O-1/confirm-payment-source",
        ok(json!({ "id": "O-1", "status": "APPROVED" })),
    )
    .await;
    expect(&server, "POST", "/v2/checkout/orders/O-1/authorize", created(json!({ "id": "O-1", "status": "COMPLETED", "purchase_units": [{ "payments": { "authorizations": [{ "id": "AUTH-1" }] } }] }))).await;
    expect(
        &server,
        "POST",
        "/v2/checkout/orders/O-1/track",
        ok(json!({ "id": "O-1" })),
    )
    .await;

    let context = ExperienceContext::new()
        .brand_name("Acme")
        .landing_page("LOGIN")
        .return_and_cancel_url("https://a/ok", "https://a/no")
        .shipping_address_change_callback("https://a/cb", &["SHIPPING_ADDRESS", "SHIPPING_ADDRESS"])
        .unwrap();
    let source = PaymentSource::new()
        .card(json!({ "number": "4111111111111111" }))
        .experience_context(context.clone())
        .stored_credential(StoredCredential::new("MERCHANT", "RECURRING", "IMMEDIATE").usage("SUBSEQUENT"));

    let order = CreateOrderRequest::capture().purchase_unit(PurchaseUnitRequest::new(Money::from_minor(1999, "USD")));
    paypal.create_order_with_payment_source(&order, &source).await.unwrap();

    let body = body_of(&server, "/v2/checkout/orders").await;
    assert_eq!(body["purchase_units"][0]["amount"]["value"], "19.99");
    assert_eq!(
        body["payment_source"]["card"]["experience_context"],
        json!({ "return_url": "https://a/ok", "cancel_url": "https://a/no" })
    );
    assert_eq!(
        body["payment_source"]["card"]["stored_credential"],
        json!({ "payment_initiator": "MERCHANT", "payment_type": "RECURRING", "usage": "SUBSEQUENT" })
    );

    let requests = server.received_requests().await.unwrap();
    let create = requests.iter().find(|r| r.url.path() == "/v2/checkout/orders").unwrap();
    assert_eq!(create.headers.get("paypal-request-id").unwrap().len(), 36);

    let paypal_source = PaymentSource::new().experience_context(context);
    paypal
        .setup_order_confirmation("O-1", &paypal_source, "ORDER_COMPLETE_ON_PAYMENT_APPROVAL")
        .await
        .unwrap();
    let confirm = body_of(&server, "/v2/checkout/orders/O-1/confirm-payment-source").await;
    assert_eq!(
        confirm["payment_source"]["paypal"]["experience_context"]["landing_page"],
        "LOGIN"
    );
    assert_eq!(
        confirm["payment_source"]["paypal"]["experience_context"]["order_update_callback_config"]["callback_events"],
        json!(["SHIPPING_ADDRESS"])
    );
    assert_eq!(confirm["processing_instruction"], "ORDER_COMPLETE_ON_PAYMENT_APPROVAL");

    let authorized = paypal.authorize_payment_order("O-1", None).await.unwrap();
    assert_eq!(authorized.authorization_id(), Some("AUTH-1"));

    paypal
        .add_tracking_for_order(
            "O-1",
            &json!({ "capture_id": "C-1", "tracking_number": "1Z", "carrier": "UPS" }),
        )
        .await
        .unwrap();
}

// ------------------------------------------------------------------------------------------
// Payments: authorizations, captures, refunds, eligibility
// ------------------------------------------------------------------------------------------

#[tokio::test]
async fn authorizations() {
    let (server, paypal) = setup().await;

    expect(
        &server,
        "GET",
        "/v2/payments/authorizations/0VF52814937998046",
        ok(json!({ "id": "0VF52814937998046", "status": "CREATED" })),
    )
    .await;
    expect(
        &server,
        "POST",
        "/v2/payments/authorizations/0VF52814937998046/capture",
        created(json!({ "id": "2GG279541U471931P", "status": "COMPLETED" })),
    )
    .await;
    expect(
        &server,
        "POST",
        "/v2/payments/authorizations/0VF52814937998046/reauthorize",
        created(json!({ "id": "8AA831015G517922L", "status": "CREATED" })),
    )
    .await;
    expect(
        &server,
        "POST",
        "/v2/payments/authorizations/0VF52814937998046/void",
        no_content(),
    )
    .await;

    let shown = paypal
        .show_authorized_payment_details("0VF52814937998046")
        .await
        .unwrap();
    assert_eq!(shown.status.as_deref(), Some("CREATED"));

    let capture = paypal
        .capture_authorized_payment("0VF52814937998046", "INV-1", "10.5", "", true)
        .await
        .unwrap();
    assert_eq!(capture.id, "2GG279541U471931P");
    assert_eq!(
        body_of(&server, "/v2/payments/authorizations/0VF52814937998046/capture").await,
        json!({ "amount": { "currency_code": "USD", "value": "10.50" }, "invoice_id": "INV-1", "final_capture": true })
    );

    let reauthorized = paypal
        .reauthorize_authorized_payment("0VF52814937998046", 10)
        .await
        .unwrap();
    assert_eq!(reauthorized.id, "8AA831015G517922L");

    assert_eq!(
        paypal.void_authorized_payment("0VF52814937998046").await.unwrap(),
        json!({})
    );
}

#[tokio::test]
async fn captures_and_refunds() {
    let (server, paypal) = setup().await;

    expect(&server, "GET", "/v2/payments/captures/2GG279541U471931P", ok(json!({ "id": "2GG279541U471931P", "status": "COMPLETED", "amount": { "currency_code": "JPY", "value": "1000" } }))).await;
    Mock::given(method("POST"))
        .and(path("/v2/payments/captures/2GG279541U471931P/refund"))
        .respond_with(created(json!({ "id": "1JU08902781691411", "status": "COMPLETED" })))
        .expect(2)
        .mount(&server)
        .await;
    expect(&server, "GET", "/v2/payments/refunds/1JU08902781691411", ok(json!({ "id": "1JU08902781691411", "status": "COMPLETED", "amount": { "currency_code": "USD", "value": "1.00" } }))).await;

    let capture = paypal.show_captured_payment_details("2GG279541U471931P").await.unwrap();
    assert_eq!(capture.amount.unwrap().value, "1000");

    let jpy = paypal.with_currency("jpy").unwrap();
    jpy.refund_captured_payment("2GG279541U471931P", "", "999.5", "Sorry")
        .await
        .unwrap();
    assert_eq!(
        body_of(&server, "/v2/payments/captures/2GG279541U471931P/refund").await,
        json!({ "amount": { "currency_code": "JPY", "value": "1000" }, "note_to_payer": "Sorry" })
    );

    paypal
        .refund_captured_payment_in_full("2GG279541U471931P", "", "")
        .await
        .unwrap();
    assert_eq!(
        body_of(&server, "/v2/payments/captures/2GG279541U471931P/refund").await,
        json!({})
    );

    let refund = paypal.show_refund_details("1JU08902781691411").await.unwrap();
    assert_eq!(refund.amount.unwrap().decimal().unwrap().to_string(), "1.00");
}

#[tokio::test]
async fn eligible_payment_methods() {
    let (server, paypal) = setup().await;

    expect(
        &server,
        "POST",
        "/v2/payments/find-eligible-methods",
        ok(json!({ "eligible_methods": { "paypal": {} } })),
    )
    .await;

    let methods = paypal.find_eligible_payment_methods(None).await.unwrap();
    assert!(methods["eligible_methods"]["paypal"].is_object());
    assert_eq!(body_of(&server, "/v2/payments/find-eligible-methods").await, json!({}));
}

// ------------------------------------------------------------------------------------------
// Subscriptions, plans, products
// ------------------------------------------------------------------------------------------

#[tokio::test]
async fn subscriptions_lifecycle() {
    let (server, paypal) = setup().await;

    expect(&server, "POST", "/v1/billing/subscriptions", created(json!({ "id": "I-BW452GLLEP1G", "status": "APPROVAL_PENDING", "links": [{ "href": "https://www.paypal.com/webapps/billing/subscriptions?ba_token=BA-1", "rel": "approve", "method": "GET" }] }))).await;
    Mock::given(method("GET"))
        .and(path("/v1/billing/subscriptions/I-BW452GLLEP1G"))
        .respond_with(ok(
            json!({ "id": "I-BW452GLLEP1G", "status": "ACTIVE", "plan_id": "P-5ML4271244454362WXNWU5NQ" }),
        ))
        .expect(2)
        .mount(&server)
        .await;
    expect(
        &server,
        "PATCH",
        "/v1/billing/subscriptions/I-BW452GLLEP1G",
        no_content(),
    )
    .await;
    for action in ["activate", "cancel", "suspend"] {
        expect(
            &server,
            "POST",
            &format!("/v1/billing/subscriptions/I-BW452GLLEP1G/{action}"),
            no_content(),
        )
        .await;
    }
    expect(
        &server,
        "POST",
        "/v1/billing/subscriptions/I-BW452GLLEP1G/capture",
        ResponseTemplate::new(202),
    )
    .await;
    expect(
        &server,
        "POST",
        "/v1/billing/subscriptions/I-BW452GLLEP1G/revise",
        ok(json!({ "plan_id": "P-2" })),
    )
    .await;
    expect(
        &server,
        "GET",
        "/v1/billing/subscriptions/I-BW452GLLEP1G/transactions",
        ok(json!({ "transactions": [] })),
    )
    .await;

    let subscription = paypal
        .create_subscription(&json!({ "plan_id": "P-5ML4271244454362WXNWU5NQ" }))
        .await
        .unwrap();
    assert_eq!(
        subscription.approve_link(),
        Some("https://www.paypal.com/webapps/billing/subscriptions?ba_token=BA-1")
    );

    let shown = paypal
        .show_subscription_details("I-BW452GLLEP1G", &["plan"])
        .await
        .unwrap();
    assert!(shown.is_active());
    assert!(paypal.is_subscription_active("I-BW452GLLEP1G").await.unwrap());

    paypal.update_subscription("I-BW452GLLEP1G", &json!([])).await.unwrap();
    paypal.reactivate_subscription("I-BW452GLLEP1G", None).await.unwrap();
    assert_eq!(
        body_of(&server, "/v1/billing/subscriptions/I-BW452GLLEP1G/activate").await,
        json!({ "reason": "Reactivating subscription" })
    );
    paypal
        .cancel_subscription("I-BW452GLLEP1G", "Not satisfied")
        .await
        .unwrap();
    paypal.suspend_subscription("I-BW452GLLEP1G", "Paused").await.unwrap();

    let captured = paypal
        .capture_subscription_payment("I-BW452GLLEP1G", "Balance", "12.3")
        .await
        .unwrap();
    assert_eq!(captured, json!({}));
    assert_eq!(
        body_of(&server, "/v1/billing/subscriptions/I-BW452GLLEP1G/capture").await,
        json!({ "note": "Balance", "capture_type": "OUTSTANDING_BALANCE", "amount": { "currency_code": "USD", "value": "12.30" } })
    );

    paypal
        .revise_subscription("I-BW452GLLEP1G", &json!({ "plan_id": "P-2" }))
        .await
        .unwrap();

    let start = "2026-11-01T00:00:00Z".parse().unwrap();
    let end = "2026-12-01T00:00:00Z".parse().unwrap();
    paypal
        .list_subscription_transactions("I-BW452GLLEP1G", Some(start), Some(end))
        .await
        .unwrap();
    assert_eq!(
        query_of(&server, "/v1/billing/subscriptions/I-BW452GLLEP1G/transactions").await,
        "start_time=2026-11-01T00%3A00%3A00Z&end_time=2026-12-01T00%3A00%3A00Z"
    );
}

#[tokio::test]
async fn subscription_builder_creates_product_plan_and_subscription() {
    let (server, paypal) = setup().await;

    expect(
        &server,
        "POST",
        "/v1/catalogs/products",
        created(json!({ "id": "PROD-XXCD1234QWER65782" })),
    )
    .await;
    expect(
        &server,
        "POST",
        "/v1/billing/plans",
        created(json!({ "id": "P-5ML4271244454362WXNWU5NQ" })),
    )
    .await;
    expect(
        &server,
        "POST",
        "/v1/billing/subscriptions",
        created(json!({ "id": "I-1", "status": "APPROVAL_PENDING" })),
    )
    .await;

    let subscription = SubscriptionBuilder::new()
        .add_product("Demo", "", "SERVICE", "SOFTWARE")
        .add_plan_trial_pricing("DAY", 7, "0", 1)
        .add_monthly_plan("Demo Plan", "Monthly", "30", 0)
        .add_setup_fee("9.99")
        .add_taxes("8.875", false)
        .add_custom_id("user-42")
        .experience_context(ExperienceContext::new().brand_name("Acme").landing_page("LOGIN"))
        .setup_subscription(&paypal, "John", "john@example.com", None)
        .await
        .unwrap();

    assert_eq!(subscription.extra["billing_plan_id"], "P-5ML4271244454362WXNWU5NQ");
    assert_eq!(subscription.extra["product_id"], "PROD-XXCD1234QWER65782");
    assert_eq!(
        body_of(&server, "/v1/catalogs/products").await,
        json!({ "name": "Demo", "type": "SERVICE", "category": "SOFTWARE" })
    );

    let plan = body_of(&server, "/v1/billing/plans").await;
    assert_eq!(plan["billing_cycles"][0]["tenure_type"], "TRIAL");
    assert_eq!(plan["billing_cycles"][1]["sequence"], 2);
    assert_eq!(
        plan["billing_cycles"][1]["pricing_scheme"]["fixed_price"]["value"],
        "30.00"
    );

    let body = body_of(&server, "/v1/billing/subscriptions").await;
    assert_eq!(body["quantity"], "1");
    assert_eq!(body["plan"]["payment_preferences"]["setup_fee"]["value"], "9.99");
    assert_eq!(
        body["plan"]["taxes"],
        json!({ "percentage": "8.875", "inclusive": false })
    );
    assert_eq!(body["application_context"], json!({ "brand_name": "Acme" }));
    assert_eq!(body["custom_id"], "user-42");
}

#[tokio::test]
async fn subscription_builder_needs_a_plan() {
    let server = wiremock::MockServer::start().await;
    let paypal = common::client(&server);

    let error = SubscriptionBuilder::new()
        .setup_subscription(&paypal, "John", "john@example.com", None)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("No billing plan set"));

    let error = SubscriptionBuilder::new()
        .add_custom_plan("X", "", "1", "FORTNIGHT", 1, 0)
        .setup_subscription(&paypal, "John", "john@example.com", None)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("Billing intervals"));
}

#[tokio::test]
async fn billing_plans_and_pricing_schemes() {
    let (server, paypal) = setup().await;

    expect(&server, "POST", "/v1/billing/plans", created(json!({ "id": "P-1" }))).await;
    Mock::given(method("GET"))
        .and(path("/v1/billing/plans"))
        .respond_with(ok(json!({ "plans": [] })))
        .expect(2)
        .mount(&server)
        .await;
    expect(
        &server,
        "GET",
        "/v1/billing/plans/P-1",
        ok(json!({ "id": "P-1", "billing_cycles": [
        { "tenure_type": "TRIAL", "sequence": 1 },
        { "tenure_type": "REGULAR", "sequence": 2 }
    ] })),
    )
    .await;
    expect(&server, "PATCH", "/v1/billing/plans/P-1", no_content()).await;
    expect(&server, "POST", "/v1/billing/plans/P-1/activate", no_content()).await;
    expect(&server, "POST", "/v1/billing/plans/P-1/deactivate", no_content()).await;
    expect(
        &server,
        "POST",
        "/v1/billing/plans/P-1/update-pricing-schemes",
        no_content(),
    )
    .await;

    let plan = BillingPlanBuilder::make()
        .for_product("PROD-1")
        .named("Pro", "")
        .annual("99", 0)
        .create(&paypal)
        .await
        .unwrap();
    assert_eq!(plan["id"], "P-1");

    paypal.with_page_size(50).list_plans().await.unwrap();
    assert_eq!(
        query_of(&server, "/v1/billing/plans").await,
        "page=1&page_size=20&total_required=true"
    );
    paypal.list_plans_for_product("PROD 1").await.unwrap();
    assert!(
        query_of(&server, "/v1/billing/plans")
            .await
            .ends_with("&product_id=PROD%201")
    );

    paypal.update_plan("P-1", &json!([])).await.unwrap();
    paypal.activate_plan("P-1").await.unwrap();
    paypal.deactivate_plan("P-1").await.unwrap();

    PlanPricingUpdate::new("P-1")
        .add_pricing_scheme("5", true, None)
        .add_pricing_scheme("50", false, None)
        .process(&paypal)
        .await
        .unwrap();
    assert_eq!(
        body_of(&server, "/v1/billing/plans/P-1/update-pricing-schemes").await,
        json!({ "pricing_schemes": [
            { "billing_cycle_sequence": 1, "pricing_scheme": { "fixed_price": { "value": "5.00", "currency_code": "USD" } } },
            { "billing_cycle_sequence": 2, "pricing_scheme": { "fixed_price": { "value": "50.00", "currency_code": "USD" } } }
        ] })
    );

    assert!(
        PlanPricingUpdate::new("P-1")
            .add_pricing_scheme("1", false, Some(100))
            .process(&paypal)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn catalog_products() {
    let (server, paypal) = setup().await;

    expect(
        &server,
        "POST",
        "/v1/catalogs/products",
        created(json!({ "id": "PROD-1" })),
    )
    .await;
    expect(&server, "GET", "/v1/catalogs/products", ok(json!({ "products": [] }))).await;
    expect(&server, "PATCH", "/v1/catalogs/products/PROD-1", no_content()).await;
    expect(
        &server,
        "GET",
        "/v1/catalogs/products/PROD-1",
        ok(json!({ "id": "PROD-1" })),
    )
    .await;

    paypal
        .create_product(&json!({ "name": "Video Streaming Service", "type": "SERVICE" }))
        .await
        .unwrap();
    paypal
        .with_page(2)
        .with_page_size(5)
        .show_totals(false)
        .list_products()
        .await
        .unwrap();
    assert_eq!(
        query_of(&server, "/v1/catalogs/products").await,
        "page=2&page_size=5&total_required=false"
    );
    paypal
        .update_product(
            "PROD-1",
            &json!([{ "op": "replace", "path": "/description", "value": "x" }]),
        )
        .await
        .unwrap();
    assert_eq!(paypal.show_product_details("PROD-1").await.unwrap()["id"], "PROD-1");
}

#[tokio::test]
async fn billing_agreements() {
    let (server, paypal) = setup().await;

    expect(
        &server,
        "POST",
        "/v1/billing-agreements/agreement-tokens",
        created(json!({ "token_id": "BA-8A802366G0648845Y" })),
    )
    .await;
    expect(
        &server,
        "GET",
        "/v1/billing-agreements/agreement-tokens/BA-8A802366G0648845Y",
        ok(json!({ "token_id": "BA-8A802366G0648845Y" })),
    )
    .await;
    expect(
        &server,
        "POST",
        "/v1/billing-agreements/agreements",
        created(json!({ "id": "B-50V812176H0783741" })),
    )
    .await;
    expect(
        &server,
        "PATCH",
        "/v1/billing-agreements/agreements/B-50V812176H0783741",
        no_content(),
    )
    .await;
    expect(
        &server,
        "GET",
        "/v1/billing-agreements/agreements/B-50V812176H0783741",
        ok(json!({ "id": "B-50V812176H0783741" })),
    )
    .await;
    expect(
        &server,
        "POST",
        "/v1/billing-agreements/agreements/B-50V812176H0783741/cancel",
        no_content(),
    )
    .await;

    paypal
        .create_billing_agreement_token(&json!({ "payer": { "payment_method": "PAYPAL" } }))
        .await
        .unwrap();
    paypal
        .get_billing_agreement_token_details("BA-8A802366G0648845Y")
        .await
        .unwrap();
    paypal.create_billing_agreement("BA-8A802366G0648845Y").await.unwrap();
    assert_eq!(
        body_of(&server, "/v1/billing-agreements/agreements").await,
        json!({ "token_id": "BA-8A802366G0648845Y" })
    );
    paypal
        .update_billing_agreement("B-50V812176H0783741", &json!([]))
        .await
        .unwrap();
    paypal
        .show_billing_agreement_details("B-50V812176H0783741")
        .await
        .unwrap();
    paypal.cancel_billing_agreement("B-50V812176H0783741").await.unwrap();
}

// ------------------------------------------------------------------------------------------
// Invoicing
// ------------------------------------------------------------------------------------------

#[tokio::test]
async fn invoices() {
    let (server, paypal) = setup().await;
    let id = "INV2-Z56S-5LLA-Q52L-CPZ5";
    let base = format!("/v2/invoicing/invoices/{id}");

    expect(
        &server,
        "POST",
        "/v2/invoicing/invoices",
        created(json!({ "href": format!("https://api-m.paypal.com{base}"), "rel": "self" })),
    )
    .await;
    expect(&server, "GET", "/v2/invoicing/invoices", ok(json!({ "items": [] }))).await;
    expect(
        &server,
        "POST",
        &format!("{base}/send"),
        ok(json!({ "href": "https://www.paypal.com/invoice/p/#Z56S5LLAQ52LCPZ5" })),
    )
    .await;
    expect(&server, "POST", &format!("{base}/remind"), no_content()).await;
    expect(&server, "POST", &format!("{base}/cancel"), no_content()).await;
    expect(
        &server,
        "POST",
        &format!("{base}/payments"),
        ok(json!({ "payment_id": "EXTR-86F38350LX4353815" })),
    )
    .await;
    expect(
        &server,
        "DELETE",
        &format!("{base}/payments/EXTR-86F38350LX4353815"),
        no_content(),
    )
    .await;
    expect(
        &server,
        "POST",
        &format!("{base}/refunds"),
        ok(json!({ "refund_id": "EXTR-2LG703375E477444T" })),
    )
    .await;
    expect(
        &server,
        "DELETE",
        &format!("{base}/refunds/EXTR-2LG703375E477444T"),
        no_content(),
    )
    .await;
    expect(
        &server,
        "POST",
        &format!("{base}/generate-qr-code"),
        ResponseTemplate::new(200)
            .set_body_string("--b\r\nContent-Type: application/octet-stream\r\n\r\niVBORw0KGgo=\r\n--b--"),
    )
    .await;
    expect(
        &server,
        "POST",
        "/v2/invoicing/generate-next-invoice-number",
        ok(json!({ "invoice_number": "ee0044" })),
    )
    .await;
    expect(&server, "GET", &base, ok(json!({ "id": id }))).await;
    expect(&server, "PUT", &base, ok(json!({ "id": id }))).await;
    expect(&server, "DELETE", &base, no_content()).await;

    paypal
        .create_invoice(&json!({ "detail": { "currency_code": "USD" } }))
        .await
        .unwrap();
    paypal.list_invoices(&["amount"]).await.unwrap();
    assert_eq!(
        query_of(&server, "/v2/invoicing/invoices").await,
        "page=1&page_size=20&total_required=true&fields=amount"
    );

    paypal
        .send_invoice(id, &InvoiceMessage::new("Your invoice", "Thanks"))
        .await
        .unwrap();
    assert_eq!(
        body_of(&server, &format!("{base}/send")).await,
        json!({ "send_to_invoicer": false, "send_to_recipient": true, "subject": "Your invoice", "note": "Thanks" })
    );
    paypal
        .send_invoice_reminder(id, &InvoiceMessage::default())
        .await
        .unwrap();
    paypal.cancel_invoice(id, &InvoiceMessage::default()).await.unwrap();

    paypal
        .register_payment_invoice(id, "2026-12-01", "BANK_TRANSFER", "10", "", "")
        .await
        .unwrap();
    assert_eq!(
        body_of(&server, &format!("{base}/payments")).await["amount"],
        json!({ "currency_code": "USD", "value": "10.00" })
    );
    paypal
        .delete_external_payment_invoice(id, "EXTR-86F38350LX4353815")
        .await
        .unwrap();
    paypal
        .refund_invoice(id, "2026-12-02", "BANK_TRANSFER", "5")
        .await
        .unwrap();
    paypal
        .delete_refund_invoice(id, "EXTR-2LG703375E477444T")
        .await
        .unwrap();

    assert_eq!(
        paypal.generate_qr_code_invoice(id, 300, 300, "PAY").await.unwrap(),
        "iVBORw0KGgo="
    );
    assert_eq!(
        body_of(&server, &format!("{base}/generate-qr-code")).await,
        json!({ "width": 300, "height": 300, "action": "pay" })
    );
    assert!(paypal.generate_qr_code_invoice(id, 100, 300, "pay").await.is_err());
    assert!(paypal.generate_qr_code_invoice(id, 300, 300, "scan").await.is_err());

    assert_eq!(
        paypal.generate_invoice_number().await.unwrap()["invoice_number"],
        "ee0044"
    );
    paypal.show_invoice_details(id).await.unwrap();
    paypal
        .update_invoice(id, &json!({ "id": id }), false, true)
        .await
        .unwrap();
    assert_eq!(query_of(&server, &base).await, "send_to_recipient=false");
    paypal.delete_invoice(id).await.unwrap();
}

#[tokio::test]
async fn invoice_templates_and_search() {
    let (server, paypal) = setup().await;

    expect(
        &server,
        "GET",
        "/v2/invoicing/templates",
        ok(json!({ "templates": [] })),
    )
    .await;
    expect(
        &server,
        "POST",
        "/v2/invoicing/templates",
        created(json!({ "id": "TEMP-1" })),
    )
    .await;
    expect(
        &server,
        "GET",
        "/v2/invoicing/templates/TEMP-1",
        ok(json!({ "id": "TEMP-1" })),
    )
    .await;
    expect(
        &server,
        "PUT",
        "/v2/invoicing/templates/TEMP-1",
        ok(json!({ "id": "TEMP-1" })),
    )
    .await;
    expect(&server, "DELETE", "/v2/invoicing/templates/TEMP-1", no_content()).await;
    expect(
        &server,
        "POST",
        "/v2/invoicing/search-invoices",
        ok(json!({ "total_items": 0, "items": [] })),
    )
    .await;

    paypal.list_invoice_templates("").await.unwrap();
    assert_eq!(
        query_of(&server, "/v2/invoicing/templates").await,
        "page=1&page_size=20&fields=all"
    );
    paypal
        .create_invoice_template(&json!({ "name": "Template" }))
        .await
        .unwrap();
    paypal.show_invoice_template_details("TEMP-1").await.unwrap();
    paypal
        .update_invoice_template("TEMP-1", &json!({ "name": "Template 2" }))
        .await
        .unwrap();
    paypal.delete_invoice_template("TEMP-1").await.unwrap();

    let filters = InvoiceSearchFilters::new()
        .recipient_email("bill-me@example.com")
        .status(&["PAID"])
        .currency_code("usd")
        .archived(Some(false));
    paypal.search_invoices(&filters).await.unwrap();
    assert_eq!(
        body_of(&server, "/v2/invoicing/search-invoices").await,
        json!({ "recipient_email": "bill-me@example.com", "status": ["PAID"], "currency_code": "USD", "archived": false })
    );

    assert!(
        paypal
            .search_invoices(&InvoiceSearchFilters::new().status(&["LOST"]))
            .await
            .is_err()
    );
}

// ------------------------------------------------------------------------------------------
// Webhooks and events
// ------------------------------------------------------------------------------------------

#[tokio::test]
async fn webhooks_crud() {
    let (server, paypal) = setup().await;

    expect(
        &server,
        "POST",
        "/v1/notifications/webhooks",
        created(json!({ "id": "0EH40505U7160970P" })),
    )
    .await;
    expect(
        &server,
        "GET",
        "/v1/notifications/webhooks",
        ok(json!({ "webhooks": [] })),
    )
    .await;
    expect(
        &server,
        "DELETE",
        "/v1/notifications/webhooks/0EH40505U7160970P",
        no_content(),
    )
    .await;
    expect(
        &server,
        "PATCH",
        "/v1/notifications/webhooks/0EH40505U7160970P",
        ok(json!({ "id": "0EH40505U7160970P" })),
    )
    .await;
    expect(
        &server,
        "GET",
        "/v1/notifications/webhooks/0EH40505U7160970P",
        ok(json!({ "id": "0EH40505U7160970P" })),
    )
    .await;
    expect(
        &server,
        "GET",
        "/v1/notifications/webhooks/0EH40505U7160970P/event-types",
        ok(json!({ "event_types": [] })),
    )
    .await;

    paypal
        .create_webhook(
            "https://example.com/paypal/webhook",
            &["PAYMENT.AUTHORIZATION.CREATED", "PAYMENT.AUTHORIZATION.VOIDED"],
        )
        .await
        .unwrap();
    assert_eq!(
        body_of(&server, "/v1/notifications/webhooks").await,
        json!({ "url": "https://example.com/paypal/webhook", "event_types": [{ "name": "PAYMENT.AUTHORIZATION.CREATED" }, { "name": "PAYMENT.AUTHORIZATION.VOIDED" }] })
    );
    paypal.list_webhooks().await.unwrap();
    paypal.delete_webhook("0EH40505U7160970P").await.unwrap();
    paypal.update_webhook("0EH40505U7160970P", &json!([])).await.unwrap();
    paypal.show_webhook_details("0EH40505U7160970P").await.unwrap();
    paypal.list_webhook_events("0EH40505U7160970P").await.unwrap();
}

#[tokio::test]
async fn webhook_events() {
    let (server, paypal) = setup().await;

    expect(
        &server,
        "GET",
        "/v1/notifications/webhooks-event-types",
        ok(json!({ "event_types": [] })),
    )
    .await;
    expect(
        &server,
        "GET",
        "/v1/notifications/webhooks-events",
        ok(json!({ "events": [] })),
    )
    .await;
    expect(
        &server,
        "GET",
        "/v1/notifications/webhooks-events/8PT597110X687430LKGECATA",
        ok(json!({ "id": "8PT597110X687430LKGECATA" })),
    )
    .await;
    expect(
        &server,
        "POST",
        "/v1/notifications/webhooks-events/8PT597110X687430LKGECATA/resend",
        ok(json!({ "id": "8PT597110X687430LKGECATA" })),
    )
    .await;
    expect(
        &server,
        "POST",
        "/v1/notifications/simulate-event",
        created(json!({ "id": "8PT597110X687430LKGECATA" })),
    )
    .await;

    paypal.list_event_types().await.unwrap();
    paypal
        .list_events(&[("event_type", "PAYMENT.CAPTURE.COMPLETED"), ("page_size", "10")])
        .await
        .unwrap();
    assert_eq!(
        query_of(&server, "/v1/notifications/webhooks-events").await,
        "event_type=PAYMENT.CAPTURE.COMPLETED&page_size=10"
    );
    paypal.show_event_details("8PT597110X687430LKGECATA").await.unwrap();
    paypal
        .resend_event_notification("8PT597110X687430LKGECATA", &["12334456"])
        .await
        .unwrap();
    assert_eq!(
        body_of(
            &server,
            "/v1/notifications/webhooks-events/8PT597110X687430LKGECATA/resend"
        )
        .await,
        json!({ "webhook_ids": ["12334456"] })
    );
    paypal
        .simulate_webhook_event("PAYMENT.CAPTURE.COMPLETED", Some("WH-1"), None, Some("2.0"))
        .await
        .unwrap();
    assert_eq!(
        body_of(&server, "/v1/notifications/simulate-event").await,
        json!({ "webhook_id": "WH-1", "event_type": "PAYMENT.CAPTURE.COMPLETED", "resource_version": "2.0" })
    );
    assert!(paypal.simulate_webhook_event("X", None, Some(""), None).await.is_err());
}

// ------------------------------------------------------------------------------------------
// Payouts and referenced payouts
// ------------------------------------------------------------------------------------------

#[tokio::test]
async fn payouts() {
    let (server, paypal) = setup().await;

    expect(
        &server,
        "POST",
        "/v1/payments/payouts",
        created(json!({ "batch_header": { "payout_batch_id": "FYXMPQTX4JC9N" } })),
    )
    .await;
    expect(
        &server,
        "GET",
        "/v1/payments/payouts/FYXMPQTX4JC9N",
        ok(json!({ "items": [] })),
    )
    .await;
    expect(
        &server,
        "GET",
        "/v1/payments/payouts-item/8AELMXH8UB2P8",
        ok(json!({ "payout_item_id": "8AELMXH8UB2P8" })),
    )
    .await;
    expect(
        &server,
        "POST",
        "/v1/payments/payouts-item/8AELMXH8UB2P8/cancel",
        ok(json!({ "transaction_status": "RETURNED" })),
    )
    .await;

    paypal
        .with_idempotency_key(None)
        .create_batch_payout(&json!({ "sender_batch_header": {}, "items": [] }))
        .await
        .unwrap();
    paypal
        .show_batch_payout_details("FYXMPQTX4JC9N", Some(2), Some(10), true)
        .await
        .unwrap();
    assert_eq!(
        query_of(&server, "/v1/payments/payouts/FYXMPQTX4JC9N").await,
        "page=2&page_size=10&total_required=true"
    );
    paypal.show_payout_item_details("8AELMXH8UB2P8").await.unwrap();
    paypal.cancel_unclaimed_payout_item("8AELMXH8UB2P8").await.unwrap();
}

#[tokio::test]
async fn referenced_payouts() {
    let (server, paypal) = setup().await;

    expect(
        &server,
        "POST",
        "/v1/payments/referenced-payouts",
        created(json!({ "links": [] })),
    )
    .await;
    expect(
        &server,
        "GET",
        "/v1/payments/referenced-payouts/CDZEC5MJ8R5HY",
        ok(json!({ "items": [] })),
    )
    .await;
    expect(
        &server,
        "POST",
        "/v1/payments/referenced-payouts-items",
        created(json!({ "item_id": "CDZEC5MJ8R5HY" })),
    )
    .await;
    expect(
        &server,
        "GET",
        "/v1/payments/referenced-payouts-items/CDZEC5MJ8R5HY",
        ok(json!({ "item_id": "CDZEC5MJ8R5HY" })),
    )
    .await;

    paypal
        .create_referenced_batch_payout(&json!({ "referenced_payouts": [] }))
        .await
        .unwrap();
    paypal
        .list_items_referenced_in_batch_payout("CDZEC5MJ8R5HY")
        .await
        .unwrap();
    paypal
        .create_referenced_batch_payout_item(&json!({ "reference_id": "2KP03934U4415543C" }))
        .await
        .unwrap();
    paypal
        .show_referenced_payout_item_details("CDZEC5MJ8R5HY")
        .await
        .unwrap();
}

// ------------------------------------------------------------------------------------------
// Disputes
// ------------------------------------------------------------------------------------------

#[tokio::test]
async fn disputes() {
    let (server, paypal) = setup().await;

    expect(&server, "GET", "/v1/customer/disputes", ok(json!({ "items": [] }))).await;
    expect(&server, "PATCH", "/v1/customer/disputes/PP-D-27803", no_content()).await;
    expect(
        &server,
        "GET",
        "/v1/customer/disputes/PP-D-27803",
        ok(json!({ "dispute_id": "PP-D-27803" })),
    )
    .await;

    paypal
        .with_page_size(100)
        .list_disputes(&[("dispute_state", "REQUIRED_ACTION,UNDER_REVIEW")])
        .await
        .unwrap();
    assert_eq!(
        query_of(&server, "/v1/customer/disputes").await,
        "page_size=50&dispute_state=REQUIRED_ACTION%2CUNDER_REVIEW"
    );
    assert_eq!(
        paypal.update_dispute("PP-D-27803", &json!([])).await.unwrap(),
        json!({})
    );
    paypal.show_dispute_details("PP-D-27803").await.unwrap();
}

#[tokio::test]
async fn dispute_actions() {
    let (server, paypal) = setup().await;
    let base = "/v1/customer/disputes/PP-D-27803";

    for action in [
        "acknowledge-return-item",
        "make-offer",
        "escalate",
        "accept-offer",
        "accept-claim",
        "require-evidence",
        "adjudicate",
        "deny-offer",
        "send-message",
        "provide-evidence",
        "provide-supporting-info",
    ] {
        expect(&server, "POST", &format!("{base}/{action}"), ok(json!({ "links": [] }))).await;
    }

    paypal
        .acknowledge_item_returned("PP-D-27803", "Received", "ITEM_RECEIVED")
        .await
        .unwrap();
    paypal
        .make_offer_to_resolve_dispute("PP-D-27803", "Offer", "25", "REFUND", None)
        .await
        .unwrap();
    assert_eq!(
        body_of(&server, &format!("{base}/make-offer")).await,
        json!({ "note": "Offer", "offer_type": "REFUND", "offer_amount": { "currency_code": "USD", "value": "25.00" } })
    );
    paypal
        .escalate_dispute_to_claim("PP-D-27803", "Escalate")
        .await
        .unwrap();
    paypal
        .accept_dispute_offer_resolution("PP-D-27803", "OK")
        .await
        .unwrap();
    paypal.accept_dispute_claim("PP-D-27803", "Accept", None).await.unwrap();
    assert_eq!(
        body_of(&server, &format!("{base}/accept-claim")).await,
        json!({ "note": "Accept", "accept_claim_type": "REFUND" })
    );
    paypal.update_dispute_status("PP-D-27803", true).await.unwrap();
    assert_eq!(
        body_of(&server, &format!("{base}/require-evidence")).await,
        json!({ "action": "SELLER_EVIDENCE" })
    );
    paypal.settle_dispute("PP-D-27803", false).await.unwrap();
    assert_eq!(
        body_of(&server, &format!("{base}/adjudicate")).await,
        json!({ "adjudication_outcome": "BUYER_FAVOR" })
    );
    paypal
        .decline_dispute_offer_resolution("PP-D-27803", "No")
        .await
        .unwrap();
    paypal.send_dispute_message("PP-D-27803", "Hello").await.unwrap();

    let dir = std::env::temp_dir().join("laravel-paypal-rest-evidence");
    std::fs::create_dir_all(&dir).unwrap();
    let pdf = dir.join("receipt.pdf");
    std::fs::write(&pdf, b"%PDF-1.4 test").unwrap();
    let txt = dir.join("notes.txt");
    std::fs::write(&txt, b"nope").unwrap();

    paypal
        .provide_dispute_evidence(
            "PP-D-27803",
            &[pdf.as_path()],
            vec![json!({ "evidence_type": "PROOF_OF_FULFILLMENT" })],
        )
        .await
        .unwrap();
    let requests = server.received_requests().await.unwrap();
    let upload = requests
        .iter()
        .find(|r| r.url.path().ends_with("/provide-evidence"))
        .unwrap();
    let content_type = upload.headers.get("content-type").unwrap().to_str().unwrap();
    assert!(content_type.starts_with("multipart/form-data; boundary="));
    let body = String::from_utf8_lossy(&upload.body);
    assert!(body.contains("name=\"input\""));
    assert!(body.contains("PROOF_OF_FULFILLMENT"));
    assert!(body.contains("filename=\"receipt.pdf\""));
    assert!(body.contains("application/pdf"));

    paypal
        .provide_dispute_supporting_info("PP-D-27803", "Notes", &[])
        .await
        .unwrap();

    let error = paypal
        .appeal_dispute("PP-D-27803", &[txt.as_path()], vec![])
        .await
        .unwrap_err();
    assert!(error.to_string().contains("Invalid evidence file"));
    assert!(
        paypal
            .appeal_dispute("PP-D-27803", &[Path::new("/missing/file.pdf")], vec![])
            .await
            .is_err()
    );
}

// ------------------------------------------------------------------------------------------
// Trackers, partner referrals, identity, reporting, vault, web profiles
// ------------------------------------------------------------------------------------------

#[tokio::test]
async fn trackers() {
    let (server, paypal) = setup().await;

    expect(
        &server,
        "POST",
        "/v1/shipping/trackers-batch",
        ok(json!({ "tracker_identifiers": [] })),
    )
    .await;
    expect(
        &server,
        "POST",
        "/v1/shipping/trackers",
        ok(json!({ "tracker_identifiers": [] })),
    )
    .await;
    expect(&server, "GET", "/v1/shipping/trackers", ok(json!({ "trackers": [] }))).await;
    expect(
        &server,
        "PUT",
        "/v1/shipping/trackers/8MC585209K746392H-443844607820",
        no_content(),
    )
    .await;
    expect(
        &server,
        "GET",
        "/v1/shipping/trackers/8MC585209K746392H-443844607820",
        ok(json!({ "status": "SHIPPED" })),
    )
    .await;

    paypal.add_batch_tracking(&json!({ "trackers": [] })).await.unwrap();
    paypal.add_tracking(&json!({ "trackers": [] })).await.unwrap();
    paypal
        .list_tracking_details("8MC585209K746392H", Some("443844607820"))
        .await
        .unwrap();
    assert_eq!(
        query_of(&server, "/v1/shipping/trackers").await,
        "transaction_id=8MC585209K746392H&tracking_number=443844607820"
    );
    paypal
        .update_tracking_details("8MC585209K746392H-443844607820", &json!({ "status": "SHIPPED" }))
        .await
        .unwrap();
    paypal
        .show_tracking_details("8MC585209K746392H-443844607820")
        .await
        .unwrap();
}

#[tokio::test]
async fn partner_referrals() {
    let (server, paypal) = setup().await;

    expect(
        &server,
        "POST",
        "/v2/customer/partner-referrals",
        created(json!({ "links": [] })),
    )
    .await;
    expect(
        &server,
        "GET",
        "/v2/customer/partner-referrals/ZjcyODU4ZWYtYTA1OC00ODIwLTk2M2EtOTZkZWQ4NmQwYzI3",
        ok(json!({})),
    )
    .await;
    expect(
        &server,
        "GET",
        "/v1/customer/partners/PARTNER-1/merchant-integrations",
        ok(json!({ "merchant_id": "M-1" })),
    )
    .await;
    expect(
        &server,
        "GET",
        "/v1/customer/partners/PARTNER-1/merchant-integrations/M-1",
        ok(json!({ "merchant_id": "M-1" })),
    )
    .await;
    expect(
        &server,
        "GET",
        "/v1/customer/partners/PARTNER-1/merchant-integrations/credentials",
        ok(json!({ "client_id": "x" })),
    )
    .await;

    paypal
        .create_partner_referral(&json!({ "operations": [] }))
        .await
        .unwrap();
    paypal
        .show_referral_data("ZjcyODU4ZWYtYTA1OC00ODIwLTk2M2EtOTZkZWQ4NmQwYzI3")
        .await
        .unwrap();
    paypal
        .list_seller_tracking_information("PARTNER-1", "T-1")
        .await
        .unwrap();
    assert_eq!(
        query_of(&server, "/v1/customer/partners/PARTNER-1/merchant-integrations").await,
        "tracking_id=T-1"
    );
    paypal.show_seller_status("PARTNER-1", "M-1").await.unwrap();
    paypal.list_merchant_credentials("PARTNER-1").await.unwrap();
}

#[tokio::test]
async fn identity() {
    let (server, paypal) = setup().await;

    expect(
        &server,
        "GET",
        "/v1/identity/openidconnect/userinfo",
        ok(json!({ "user_id": "U-1" })),
    )
    .await;
    expect(&server, "GET", "/v2/scim/Users", ok(json!({ "Resources": [] }))).await;
    expect(&server, "GET", "/v2/scim/Users/U-1", ok(json!({ "id": "U-1" }))).await;
    expect(&server, "DELETE", "/v2/scim/Users/U-1", no_content()).await;
    expect(
        &server,
        "POST",
        "/v1/identity/applications",
        created(json!({ "client_id": "C-1" })),
    )
    .await;
    expect(&server, "POST", "/v1/identity/account-settings", no_content()).await;
    expect(
        &server,
        "POST",
        "/v1/identity/account-settings/deactivate",
        no_content(),
    )
    .await;
    expect(
        &server,
        "POST",
        "/v1/identity/generate-token",
        ok(json!({ "client_token": "eyJ...", "expires_in": 3600 })),
    )
    .await;

    assert_eq!(paypal.show_profile_info().await.unwrap()["user_id"], "U-1");
    assert_eq!(
        query_of(&server, "/v1/identity/openidconnect/userinfo").await,
        "schema=openid"
    );
    paypal
        .list_users(Some("userName eq \"x\""), Some(1), Some(10))
        .await
        .unwrap();
    assert_eq!(
        query_of(&server, "/v2/scim/Users").await,
        "filter=userName%20eq%20%22x%22&startIndex=1&count=10"
    );
    paypal.show_user_details("U-1").await.unwrap();
    paypal.delete_user("U-1").await.unwrap();

    paypal
        .create_merchant_application(&MerchantApplication {
            client_name: "Acme".to_owned(),
            redirect_uris: vec!["https://a/cb".to_owned()],
            contacts: vec!["ops@a".to_owned()],
            payer_id: "PAYER".to_owned(),
            migrated_app: "APP-1".to_owned(),
            ..MerchantApplication::default()
        })
        .await
        .unwrap();
    assert_eq!(
        body_of(&server, "/v1/identity/applications").await["application_type"],
        "web"
    );
    paypal.set_account_properties(&[json!("FEATURE")], None).await.unwrap();
    assert_eq!(
        body_of(&server, "/v1/identity/account-settings").await["account_property"],
        "BRAINTREE_MERCHANT"
    );
    paypal.disable_account_properties(None).await.unwrap();
    assert_eq!(paypal.get_client_token().await.unwrap()["client_token"], "eyJ...");
}

#[tokio::test]
async fn fastlane_client_token_uses_the_oauth_endpoint() {
    let server = wiremock::MockServer::start().await;
    common::mount_token(&server, 1).await;
    let paypal = common::client(&server);

    let token = paypal
        .generate_fastlane_client_token(&["example.com", "shop.example.com"])
        .await
        .unwrap();
    assert_eq!(token["token_type"], "Bearer");

    let requests = server.received_requests().await.unwrap();
    let body = String::from_utf8_lossy(&requests[0].body).to_string();
    assert_eq!(
        body,
        "grant_type=client_credentials&response_type=client_token&domains%5B%5D=example.com%2Cshop.example.com"
    );
}

#[tokio::test]
async fn reporting() {
    let (server, paypal) = setup().await;

    Mock::given(method("GET"))
        .and(path("/v1/reporting/transactions"))
        .respond_with(ok(
            json!({ "transaction_details": [{ "transaction_info": { "transaction_id": "5TY05013RG002845M" } }] }),
        ))
        .expect(4)
        .mount(&server)
        .await;
    expect(&server, "GET", "/v1/reporting/balances", ok(json!({ "balances": [] }))).await;

    let start = "2026-11-01T00:00:00Z".parse().unwrap();
    let end = "2026-11-30T23:59:59Z".parse().unwrap();

    paypal
        .list_transactions_for_date_range(start, end, "all")
        .await
        .unwrap();
    assert_eq!(
        query_of(&server, "/v1/reporting/transactions").await,
        "start_date=2026-11-01T00%3A00%3A00Z&end_date=2026-11-30T23%3A59%3A59Z&fields=all&page=1&page_size=20"
    );
    paypal.list_transactions_by_type("T0006", start, end).await.unwrap();
    paypal.list_transactions_by_status("S", start, end).await.unwrap();

    let found = paypal
        .get_transaction_details("5TY05013RG002845M", 90)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(found["transaction_info"]["transaction_id"], "5TY05013RG002845M");

    paypal.list_balances(Some(end), Some("EUR")).await.unwrap();
    assert_eq!(
        query_of(&server, "/v1/reporting/balances").await,
        "currency_code=EUR&as_of_time=2026-11-30T23%3A59%3A59Z"
    );
}

#[tokio::test]
async fn payment_method_tokens() {
    let (server, paypal) = setup().await;

    expect(
        &server,
        "POST",
        "/v3/vault/payment-tokens",
        created(json!({ "id": "8kk8451t" })),
    )
    .await;
    expect(
        &server,
        "GET",
        "/v3/vault/payment-tokens",
        ok(json!({ "payment_tokens": [] })),
    )
    .await;
    expect(
        &server,
        "GET",
        "/v3/vault/payment-tokens/8kk8451t",
        ok(json!({ "id": "8kk8451t" })),
    )
    .await;
    expect(&server, "DELETE", "/v3/vault/payment-tokens/8kk8451t", no_content()).await;
    expect(
        &server,
        "POST",
        "/v3/vault/setup-tokens",
        created(json!({ "id": "5C991763VB2781612" })),
    )
    .await;
    expect(
        &server,
        "GET",
        "/v3/vault/setup-tokens/5C991763VB2781612",
        ok(json!({ "id": "5C991763VB2781612" })),
    )
    .await;
    expect(
        &server,
        "DELETE",
        "/v3/vault/setup-tokens/5C991763VB2781612",
        no_content(),
    )
    .await;

    let source = PaymentSource::new()
        .token("5C991763VB2781612", "SETUP_TOKEN")
        .customer_id("customer_4029352050");
    paypal.send_payment_method_request(&source, false).await.unwrap();
    assert_eq!(
        body_of(&server, "/v3/vault/payment-tokens").await,
        json!({ "payment_source": { "token": { "id": "5C991763VB2781612", "type": "SETUP_TOKEN" } }, "customer": { "id": "customer_4029352050" } })
    );

    paypal
        .list_payment_source_tokens("customer_4029352050", 1, 5, true)
        .await
        .unwrap();
    assert_eq!(
        query_of(&server, "/v3/vault/payment-tokens").await,
        "customer_id=customer_4029352050&page=1&page_size=5&total_required=true"
    );
    assert!(paypal.list_payment_source_tokens("", 1, 5, true).await.is_err());
    paypal.show_payment_source_token_details("8kk8451t").await.unwrap();
    paypal.delete_payment_source_token("8kk8451t").await.unwrap();

    let card = PaymentSource::new()
        .card(json!({ "name": "John Doe" }))
        .card_billing_address("2211 N First Street", "San Jose", "CA", "95131", "US", "")
        .card_vaulting("ON_SUCCESS")
        .card_verification("SCA_ALWAYS");
    paypal.send_payment_method_request(&card, true).await.unwrap();
    assert_eq!(
        body_of(&server, "/v3/vault/setup-tokens").await["payment_source"]["card"],
        json!({
            "name": "John Doe",
            "billing_address": { "address_line_1": "2211 N First Street", "admin_area_2": "San Jose", "admin_area_1": "CA", "postal_code": "95131", "country_code": "US" },
            "attributes": { "vault": { "store_in_vault": "ON_SUCCESS" }, "verification": { "method": "SCA_ALWAYS" } }
        })
    );
    paypal
        .show_payment_setup_token_details("5C991763VB2781612")
        .await
        .unwrap();
    paypal.delete_payment_setup_token("5C991763VB2781612").await.unwrap();
}

#[tokio::test]
async fn web_experience_profiles() {
    let (server, paypal) = setup().await;

    expect(&server, "GET", "/v1/payment-experience/web-profiles", ok(json!([]))).await;
    expect(
        &server,
        "POST",
        "/v1/payment-experience/web-profiles",
        created(json!({ "id": "XP-GCUV-X35G-HNEY-5MJY" })),
    )
    .await;
    expect(
        &server,
        "DELETE",
        "/v1/payment-experience/web-profiles/XP-GCUV-X35G-HNEY-5MJY",
        no_content(),
    )
    .await;
    expect(
        &server,
        "PATCH",
        "/v1/payment-experience/web-profiles/XP-GCUV-X35G-HNEY-5MJY",
        no_content(),
    )
    .await;
    expect(
        &server,
        "PUT",
        "/v1/payment-experience/web-profiles/XP-GCUV-X35G-HNEY-5MJY",
        no_content(),
    )
    .await;
    expect(
        &server,
        "GET",
        "/v1/payment-experience/web-profiles/XP-GCUV-X35G-HNEY-5MJY",
        ok(json!({ "id": "XP-GCUV-X35G-HNEY-5MJY" })),
    )
    .await;

    assert_eq!(paypal.list_web_experience_profiles().await.unwrap(), json!([]));
    paypal
        .create_web_experience_profile(&json!({ "name": "exp-profile" }))
        .await
        .unwrap();
    let requests = server.received_requests().await.unwrap();
    let create = requests
        .iter()
        .find(|r| r.method.as_str() == "POST" && r.url.path() == "/v1/payment-experience/web-profiles")
        .unwrap();
    assert!(create.headers.get("paypal-request-id").is_some());

    paypal
        .delete_web_experience_profile("XP-GCUV-X35G-HNEY-5MJY")
        .await
        .unwrap();
    paypal
        .patch_web_experience_profile("XP-GCUV-X35G-HNEY-5MJY", &json!([]))
        .await
        .unwrap();
    paypal
        .update_web_experience_profile("XP-GCUV-X35G-HNEY-5MJY", &json!({ "name": "x" }))
        .await
        .unwrap();
    paypal
        .show_web_experience_profile_details("XP-GCUV-X35G-HNEY-5MJY")
        .await
        .unwrap();
}

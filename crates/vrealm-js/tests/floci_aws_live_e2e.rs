//! Mandatory live AWS emulator qualification: one scoped Floci, no cloud credentials.
//! Docker/image failures fail the suite, rather than silently skipping live coverage.

use std::{fs, path::Path, process::Command, sync::Arc, time::Duration};

use reqwest::Client;
use serde_json::{Value, json};
use vrealm_core::InMemoryTelemetrySink;
use vrealm_js::{EngineConfig, ExecutionMode, OnDrift, PlanAction, VrealmEngine};
use vrealm_state::{AgeParty, LocalFsBackend, StateBackend};

const IMAGE: &str = "floci/floci:latest";
// Synthetic Floci account/region routing, deliberately not a valid AWS signature.
const AUTH: &str = "AWS4-HMAC-SHA256 Credential=000000000000/20000101/us-east-1/__SERVICE__/aws4_request, SignedHeaders=host, Signature=00";

struct Floci {
    id: String,
    registry: String,
    network: String,
    endpoint: String,
    client: Client,
}

impl Drop for Floci {
    fn drop(&mut self) {
        for id in [&self.id, &self.registry] {
            if !id.is_empty() {
                let result = Command::new("docker").args(["rm", "-f", "-v", id]).output();
                if !result.is_ok_and(|output| output.status.success()) {
                    eprintln!("Live test container cleanup failed");
                }
            }
        }
        if !self.network.is_empty() {
            let result = Command::new("docker")
                .args(["network", "rm", &self.network])
                .output();
            if !result.is_ok_and(|output| output.status.success()) {
                eprintln!("Live test network cleanup failed");
            }
        }
    }
}

fn docker(args: &[&str]) -> String {
    let output = Command::new("docker")
        .args(args)
        .output()
        .expect("Docker is required for live Floci tests");
    assert!(
        output.status.success(),
        "Docker command failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

impl Floci {
    fn cleanup(&mut self) {
        for id in [&mut self.id, &mut self.registry] {
            docker(&["rm", "-f", "-v", id]);
            id.clear();
        }
        docker(&["network", "rm", &self.network]);
        self.network.clear();
    }

    async fn start() -> Self {
        let namespace = tempfile::tempdir().unwrap();
        let name = format!(
            "vrealm-live-{}",
            namespace
                .path()
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .replace('.', "-")
        );
        let client = Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap();
        let network = docker(&["network", "create", &name]);
        // Own the network and every created container before another operation can fail.
        let mut floci = Self {
            id: String::new(),
            registry: String::new(),
            network,
            endpoint: String::new(),
            client,
        };
        // ECR's non-force delete checks an actual OCI registry, even for empty
        // repositories. Keep it private to this network; no Docker socket or
        // cloud credentials enter Floci. Hybrid storage avoids Floci attempting
        // to prune a registry it did not start; both containers are removed here.
        floci.registry = docker(&[
            "create",
            "--network",
            &name,
            "--network-alias",
            "floci-aws-live-registry",
            "--network-alias",
            "floci-live-registry",
            "--env",
            "REGISTRY_STORAGE_DELETE_ENABLED=true",
            "registry:2",
        ]);
        docker(&["start", &floci.registry]);
        floci.id = docker(&[
            "create",
            "--network",
            &name,
            "--env",
            "FLOCI_STORAGE_MODE=hybrid",
            "--env",
            "FLOCI_SERVICES_ECR_REGISTRY_CONTAINER_NAME=live-registry",
            "--publish",
            "127.0.0.1::4566",
            IMAGE,
        ]);
        docker(&["start", &floci.id]);
        let binding = docker(&["port", &floci.id, "4566/tcp"]);
        assert!(binding.starts_with("127.0.0.1:"));
        floci.endpoint = format!("http://{binding}");
        let ready = tokio::time::timeout(Duration::from_secs(60), async {
            loop {
                if floci
                    .client
                    .get(format!("{}/_localstack/health", floci.endpoint))
                    .send()
                    .await
                    .is_ok_and(|response| response.status().is_success())
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await;
        assert!(ready.is_ok(), "Floci health did not become ready");
        eprintln!(
            "Live Floci image: {}",
            docker(&["inspect", "--format", "{{.Image}}", &floci.id])
        );
        floci
    }

    async fn json(&self, service: &str, target: &str, body: Value) -> Value {
        let response = self
            .client
            .post(&self.endpoint)
            .header("authorization", AUTH.replace("__SERVICE__", service))
            .header("x-amz-target", target)
            .header(
                "content-type",
                if service == "dynamodb" {
                    "application/x-amz-json-1.0"
                } else {
                    "application/x-amz-json-1.1"
                },
            )
            .json(&body)
            .send()
            .await
            .unwrap();
        let status = response.status();
        let text = response.text().await.unwrap();
        assert!(status.is_success(), "{service} {target}: {status}");
        if text.is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap()
        }
    }

    async fn query(&self, service: &str, action: &str, params: &[(&str, &str)]) -> String {
        let version = match service {
            "sqs" => "2012-11-05",
            "sns" => "2010-03-31",
            "iam" => "2010-05-08",
            _ => panic!("unsupported query service"),
        };
        let mut fields = vec![("Action", action), ("Version", version)];
        fields.extend_from_slice(params);
        let response = self
            .client
            .post(&self.endpoint)
            .header("authorization", AUTH.replace("__SERVICE__", service))
            .form(&fields)
            .send()
            .await
            .unwrap();
        let status = response.status();
        let text = response.text().await.unwrap();
        assert!(status.is_success(), "{service} {action}: {status}");
        text
    }

    async fn bucket(&self, name: &str, delete: bool) {
        let response = self
            .client
            .request(
                if delete {
                    reqwest::Method::DELETE
                } else {
                    reqwest::Method::HEAD
                },
                format!("{}/{name}", self.endpoint),
            )
            .header("authorization", AUTH.replace("__SERVICE__", "s3"))
            .send()
            .await
            .unwrap();
        assert!(
            response.status().is_success(),
            "S3 bucket operation: {}",
            response.status()
        );
    }
}

fn copy_provider(source: &Path, target: &Path) {
    fs::create_dir_all(target).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        if entry
            .path()
            .extension()
            .is_some_and(|extension| extension == "ts")
        {
            fs::copy(entry.path(), target.join(entry.file_name())).unwrap();
        }
    }
}

struct Case {
    symbol: &'static str,
    initial: Value,
    changed: Value,
}

fn cases() -> Vec<Case> {
    let renamed = |symbol| Case {
        symbol,
        initial: json!({"name": "live-initial"}),
        changed: json!({"name": "live-updated"}),
    };
    vec![
        renamed("s3Bucket"),
        Case {
            symbol: "sqsQueue",
            initial: json!({"name":"live-queue","attributes":{"VisibilityTimeout":"30"}}),
            changed: json!({"name":"live-queue","attributes":{"VisibilityTimeout":"45"}}),
        },
        renamed("snsTopic"),
        Case {
            symbol: "iamRole",
            initial: json!({"name":"live-role","assumeRolePolicy":{"Version":"2012-10-17","Statement":[]}}),
            changed: json!({"name":"live-role","assumeRolePolicy":{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"Service":"lambda.amazonaws.com"},"Action":"sts:AssumeRole"}]}}),
        },
        Case {
            symbol: "dynamoTable",
            initial: json!({"name":"live-initial","attributeDefinitions":[{"AttributeName":"pk","AttributeType":"S"}],"keySchema":[{"AttributeName":"pk","KeyType":"HASH"}]}),
            changed: json!({"name":"live-updated","attributeDefinitions":[{"AttributeName":"pk","AttributeType":"S"}],"keySchema":[{"AttributeName":"pk","KeyType":"HASH"}]}),
        },
        Case {
            symbol: "ssmParameter",
            initial: json!({"name":"/live/parameter","value":"initial","type":"String"}),
            changed: json!({"name":"/live/parameter","value":"updated","type":"String"}),
        },
        Case {
            symbol: "kmsKey",
            initial: json!({"description":"initial","deletionWindowDays":7}),
            changed: json!({"description":"updated","deletionWindowDays":7}),
        },
        Case {
            symbol: "secret",
            initial: json!({"name":"live-secret","description":"initial"}),
            changed: json!({"name":"live-secret","description":"updated"}),
        },
        Case {
            symbol: "logGroup",
            initial: json!({"name":"/live/logs","retentionInDays":7}),
            changed: json!({"name":"/live/logs","retentionInDays":14}),
        },
        renamed("eventBus"),
        Case {
            symbol: "eventRule",
            initial: json!({"name":"live-rule","eventPattern":{"source":["live"]},"description":"initial"}),
            changed: json!({"name":"live-rule","eventPattern":{"source":["live.updated"]},"description":"updated","state":"DISABLED"}),
        },
        Case {
            symbol: "ecrRepository",
            initial: json!({"name":"live-repository","imageTagMutability":"MUTABLE"}),
            changed: json!({"name":"live-repository","imageTagMutability":"IMMUTABLE"}),
        },
        Case {
            symbol: "kinesisStream",
            initial: json!({"name":"live-stream","shardCount":1}),
            changed: json!({"name":"live-stream","shardCount":2}),
        },
    ]
}

async fn out_of_band(floci: &Floci, case: &Case, state: &Value) {
    let name = case.changed["name"].as_str().unwrap_or_default();
    match case.symbol {
        "s3Bucket" => floci.bucket(name, true).await,
        "sqsQueue" => {
            floci
                .query(
                    "sqs",
                    "SetQueueAttributes",
                    &[
                        ("QueueUrl", state["queueUrl"].as_str().unwrap()),
                        ("Attribute.1.Name", "VisibilityTimeout"),
                        ("Attribute.1.Value", "99"),
                    ],
                )
                .await;
        }
        "snsTopic" => {
            floci
                .query(
                    "sns",
                    "DeleteTopic",
                    &[("TopicArn", state["arn"].as_str().unwrap())],
                )
                .await;
        }
        "iamRole" => {
            floci
                .query(
                    "iam",
                    "UpdateAssumeRolePolicy",
                    &[
                        ("RoleName", name),
                        (
                            "PolicyDocument",
                            r#"{"Version":"2012-10-17","Statement":[]}"#,
                        ),
                    ],
                )
                .await;
        }
        "dynamoTable" => {
            floci
                .json(
                    "dynamodb",
                    "DynamoDB_20120810.DeleteTable",
                    json!({"TableName":name}),
                )
                .await;
            floci
                .json(
                    "dynamodb",
                    "DynamoDB_20120810.CreateTable",
                    json!({
                        "TableName":name, "BillingMode":"PAY_PER_REQUEST",
                        "AttributeDefinitions":[{"AttributeName":"pk","AttributeType":"N"}],
                        "KeySchema":[{"AttributeName":"pk","KeyType":"HASH"}]
                    }),
                )
                .await;
        }
        "ssmParameter" => {
            floci
                .json(
                    "ssm",
                    "AmazonSSM.PutParameter",
                    json!({"Name":name,"Value":"out-of-band","Type":"String","Overwrite":true}),
                )
                .await;
        }
        "kmsKey" => {
            floci
                .json(
                    "kms",
                    "TrentService.UpdateKeyDescription",
                    json!({"KeyId":state["keyId"],"Description":"out-of-band"}),
                )
                .await;
        }
        "secret" => {
            floci
                .json(
                    "secretsmanager",
                    "secretsmanager.UpdateSecret",
                    json!({"SecretId":name,"Description":"out-of-band"}),
                )
                .await;
        }
        "logGroup" => {
            floci
                .json(
                    "logs",
                    "Logs_20140328.PutRetentionPolicy",
                    json!({"logGroupName":name,"retentionInDays":30}),
                )
                .await;
        }
        "eventBus" => {
            floci
                .json("events", "AWSEvents.DeleteEventBus", json!({"Name":name}))
                .await;
        }
        "eventRule" => {
            floci.json("events", "AWSEvents.PutRule", json!({"Name":name,"EventPattern":"{\"source\":[\"drift\"]}","Description":"out-of-band","State":"ENABLED"})).await;
        }
        "ecrRepository" => {
            floci
                .json(
                    "ecr",
                    "AmazonEC2ContainerRegistry_V20150921.DeleteRepository",
                    json!({"repositoryName":name}),
                )
                .await;
        }
        "kinesisStream" => {
            floci
                .json(
                    "kinesis",
                    "Kinesis_20131202.DeleteStream",
                    json!({"StreamName":name}),
                )
                .await;
        }
        _ => panic!("missing drift fixture"),
    }
}

async fn verify_remote(floci: &Floci, case: &Case, state: &Value) {
    let name = case.changed["name"].as_str().unwrap_or_default();
    match case.symbol {
        "s3Bucket" => floci.bucket(name, false).await,
        "sqsQueue" => {
            let text = floci
                .query(
                    "sqs",
                    "GetQueueAttributes",
                    &[
                        ("QueueUrl", state["queueUrl"].as_str().unwrap()),
                        ("AttributeName.1", "VisibilityTimeout"),
                    ],
                )
                .await;
            assert!(text.contains(">45<"), "{text}");
        }
        "snsTopic" => {
            floci
                .query(
                    "sns",
                    "GetTopicAttributes",
                    &[("TopicArn", state["arn"].as_str().unwrap())],
                )
                .await;
        }
        "iamRole" => {
            let text = floci.query("iam", "GetRole", &[("RoleName", name)]).await;
            assert!(text.contains("lambda.amazonaws.com"), "{text}");
        }
        "dynamoTable" => {
            let value = floci
                .json(
                    "dynamodb",
                    "DynamoDB_20120810.DescribeTable",
                    json!({"TableName":name}),
                )
                .await;
            assert_eq!(value["Table"]["TableName"], name);
            assert_eq!(
                value["Table"]["AttributeDefinitions"],
                case.changed["attributeDefinitions"]
            );
        }
        "ssmParameter" => {
            let value = floci
                .json("ssm", "AmazonSSM.GetParameter", json!({"Name":name}))
                .await;
            assert_eq!(value["Parameter"]["Value"], "updated");
        }
        "kmsKey" => {
            let value = floci
                .json(
                    "kms",
                    "TrentService.DescribeKey",
                    json!({"KeyId":state["keyId"]}),
                )
                .await;
            assert_eq!(value["KeyMetadata"]["Description"], "updated");
        }
        "secret" => {
            let value = floci
                .json(
                    "secretsmanager",
                    "secretsmanager.DescribeSecret",
                    json!({"SecretId":name}),
                )
                .await;
            assert_eq!(value["Description"], "updated");
        }
        "logGroup" => {
            let value = floci
                .json(
                    "logs",
                    "Logs_20140328.DescribeLogGroups",
                    json!({"logGroupNamePrefix":name}),
                )
                .await;
            assert_eq!(value["logGroups"][0]["retentionInDays"], 14);
        }
        "eventBus" => {
            let value = floci
                .json("events", "AWSEvents.DescribeEventBus", json!({"Name":name}))
                .await;
            assert_eq!(value["Name"], name);
        }
        "eventRule" => {
            let value = floci
                .json("events", "AWSEvents.DescribeRule", json!({"Name":name}))
                .await;
            assert_eq!(value["Description"], "updated");
            assert_eq!(value["State"], "DISABLED");
            assert_eq!(
                serde_json::from_str::<Value>(value["EventPattern"].as_str().unwrap()).unwrap(),
                case.changed["eventPattern"]
            );
        }
        "ecrRepository" => {
            let value = floci
                .json(
                    "ecr",
                    "AmazonEC2ContainerRegistry_V20150921.DescribeRepositories",
                    json!({"repositoryNames":[name]}),
                )
                .await;
            assert_eq!(value["repositories"][0]["imageTagMutability"], "IMMUTABLE");
        }
        "kinesisStream" => {
            let value = floci
                .json(
                    "kinesis",
                    "Kinesis_20131202.DescribeStreamSummary",
                    json!({"StreamName":name}),
                )
                .await;
            assert_eq!(value["StreamDescriptionSummary"]["OpenShardCount"], 2);
        }
        _ => panic!("missing verification fixture"),
    }
}

async fn verify_removed(floci: &Floci, symbol: &str, props: &Value, state: &Value) {
    let name = props["name"].as_str().unwrap_or_default();
    if symbol == "kmsKey" {
        let value = floci
            .json(
                "kms",
                "TrentService.DescribeKey",
                json!({"KeyId":state["keyId"]}),
            )
            .await;
        assert_eq!(value["KeyMetadata"]["KeyState"], "PendingDeletion");
        return;
    }
    let (service, target, body, code) = match symbol {
        "dynamoTable" => (
            "dynamodb",
            "DynamoDB_20120810.DescribeTable",
            json!({"TableName":name}),
            "ResourceNotFoundException",
        ),
        "ssmParameter" => (
            "ssm",
            "AmazonSSM.GetParameter",
            json!({"Name":name}),
            "ParameterNotFound",
        ),
        "secret" => (
            "secretsmanager",
            "secretsmanager.DescribeSecret",
            json!({"SecretId":name}),
            "ResourceNotFoundException",
        ),
        "eventBus" => (
            "events",
            "AWSEvents.DescribeEventBus",
            json!({"Name":name}),
            "ResourceNotFoundException",
        ),
        "eventRule" => (
            "events",
            "AWSEvents.DescribeRule",
            json!({"Name":name}),
            "ResourceNotFoundException",
        ),
        "ecrRepository" => (
            "ecr",
            "AmazonEC2ContainerRegistry_V20150921.DescribeRepositories",
            json!({"repositoryNames":[name]}),
            "RepositoryNotFoundException",
        ),
        "kinesisStream" => (
            "kinesis",
            "Kinesis_20131202.DescribeStreamSummary",
            json!({"StreamName":name}),
            "ResourceNotFoundException",
        ),
        "logGroup" => {
            let value = floci
                .json(
                    "logs",
                    "Logs_20140328.DescribeLogGroups",
                    json!({"logGroupNamePrefix":name}),
                )
                .await;
            assert!(
                !value["logGroups"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|group| group["logGroupName"] == name)
            );
            return;
        }
        "s3Bucket" => {
            let response = floci
                .client
                .head(format!("{}/{name}", floci.endpoint))
                .header("authorization", AUTH.replace("__SERVICE__", "s3"))
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), reqwest::StatusCode::NOT_FOUND);
            return;
        }
        "sqsQueue" | "snsTopic" | "iamRole" => {
            let (service, action, version, key, value, code) = match symbol {
                "sqsQueue" => (
                    "sqs",
                    "GetQueueUrl",
                    "2012-11-05",
                    "QueueName",
                    name,
                    "NonExistentQueue",
                ),
                "snsTopic" => (
                    "sns",
                    "GetTopicAttributes",
                    "2010-03-31",
                    "TopicArn",
                    state["arn"].as_str().unwrap(),
                    "NotFound",
                ),
                _ => (
                    "iam",
                    "GetRole",
                    "2010-05-08",
                    "RoleName",
                    name,
                    "NoSuchEntity",
                ),
            };
            let response = floci
                .client
                .post(&floci.endpoint)
                .header("authorization", AUTH.replace("__SERVICE__", service))
                .form(&[("Action", action), ("Version", version), (key, value)])
                .send()
                .await
                .unwrap();
            assert!(!response.status().is_success());
            let text = response.text().await.unwrap();
            assert!(text.contains(code), "{symbol} teardown: {text}");
            return;
        }
        _ => panic!("missing teardown assertion"),
    };
    let response = floci
        .client
        .post(&floci.endpoint)
        .header("authorization", AUTH.replace("__SERVICE__", service))
        .header("x-amz-target", target)
        .header(
            "content-type",
            if service == "dynamodb" {
                "application/x-amz-json-1.0"
            } else {
                "application/x-amz-json-1.1"
            },
        )
        .json(&body)
        .send()
        .await
        .unwrap();
    assert!(!response.status().is_success());
    let value: Value = response.json().await.unwrap();
    assert!(
        value["__type"]
            .as_str()
            .is_some_and(|kind| kind.ends_with(code)),
        "{symbol} teardown: {value}"
    );
}

#[tokio::test]
async fn live_floci_12_services_13_resources_crud_update_drift_destroy() {
    let mut floci = Floci::start().await;
    let root = tempfile::tempdir().unwrap();
    copy_provider(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../providers/aws"),
        &root.path().join("aws"),
    );
    let entry = root.path().join("entry.ts");
    for case in cases() {
        let state_root = root.path().join(case.symbol);
        let backend = LocalFsBackend::new(&state_root);
        let mut engine = VrealmEngine::new(EngineConfig {
            project: "live".into(),
            stage: "test".into(),
            state_root,
            age_party: AgeParty::generate().unwrap(),
            telemetry_sink: Arc::new(InMemoryTelemetrySink::new(128)),
        })
        .unwrap();
        let source = |props: &Value| {
            format!(
                "import {{ aws }} from './aws/mod.ts';\naws.{}('live/resource', {{...{}, region:'us-east-1', endpointUrl:{}}});",
                case.symbol,
                props,
                serde_json::to_string(&floci.endpoint).unwrap()
            )
        };
        fs::write(&entry, source(&case.initial)).unwrap();
        engine.load(&entry).await.unwrap();
        let plan = engine
            .plan(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap();
        assert!(
            matches!(plan.actions[0].action, PlanAction::Create),
            "{}: {plan:?}",
            case.symbol
        );
        let report = engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap();
        assert_eq!(report.applied.len(), 1, "{}", case.symbol);
        let noop = engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap();
        assert!(noop.applied.is_empty(), "{} reapply: {noop:?}", case.symbol);
        let initial_outputs = backend
            .read_resource("live", "test", "live/resource")
            .unwrap()
            .unwrap()["outputs"]
            .clone();

        fs::write(&entry, source(&case.changed)).unwrap();
        engine.load(&entry).await.unwrap();
        let changed = engine
            .plan(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap();
        assert!(
            matches!(
                changed.actions[0].action,
                PlanAction::Update { .. } | PlanAction::Replace { .. }
            ),
            "{}: {changed:?}",
            case.symbol
        );
        let update = engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap();
        assert_eq!(update.applied.len(), 1, "{}", case.symbol);
        if case.initial["name"] != case.changed["name"] {
            verify_removed(&floci, case.symbol, &case.initial, &initial_outputs).await;
        }
        let outputs = backend
            .read_resource("live", "test", "live/resource")
            .unwrap()
            .unwrap()["outputs"]
            .clone();
        verify_remote(&floci, &case, &outputs).await;
        let stable = engine
            .plan(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap();
        assert!(stable.is_noop(), "{} after update: {stable:?}", case.symbol);

        if case.symbol == "logGroup" {
            let mut unlimited = case.changed.clone();
            unlimited.as_object_mut().unwrap().remove("retentionInDays");
            fs::write(&entry, source(&unlimited)).unwrap();
            engine.load(&entry).await.unwrap();
            assert_eq!(
                engine
                    .apply(ExecutionMode::Strict, OnDrift::Autofix)
                    .await
                    .unwrap()
                    .applied
                    .len(),
                1
            );
            let groups = floci
                .json(
                    "logs",
                    "Logs_20140328.DescribeLogGroups",
                    json!({"logGroupNamePrefix":unlimited["name"]}),
                )
                .await;
            assert!(groups["logGroups"][0]["retentionInDays"].is_null());
            assert!(
                engine
                    .plan(ExecutionMode::Strict, OnDrift::Autofix)
                    .await
                    .unwrap()
                    .is_noop()
            );
            fs::write(&entry, source(&case.changed)).unwrap();
            engine.load(&entry).await.unwrap();
            assert_eq!(
                engine
                    .apply(ExecutionMode::Strict, OnDrift::Autofix)
                    .await
                    .unwrap()
                    .applied
                    .len(),
                1
            );
            verify_remote(&floci, &case, &outputs).await;
            eprintln!("logGroup: DeleteRetentionPolicy + PutRetentionPolicy verified");
        }

        out_of_band(&floci, &case, &outputs).await;
        let drift = engine.drift().await.unwrap();
        assert!(drift.has_drift(), "{}: {drift:?}", case.symbol);
        let repair = engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap();
        assert_eq!(repair.applied.len(), 1, "{}: {repair:?}", case.symbol);
        let outputs = backend
            .read_resource("live", "test", "live/resource")
            .unwrap()
            .unwrap()["outputs"]
            .clone();
        verify_remote(&floci, &case, &outputs).await;
        assert!(
            engine
                .plan(ExecutionMode::Strict, OnDrift::Autofix)
                .await
                .unwrap()
                .is_noop(),
            "{} did not converge",
            case.symbol
        );

        let destroyed = engine.destroy().await.unwrap();
        assert_eq!(destroyed.destroyed, ["live/resource"], "{}", case.symbol);
        assert!(
            backend
                .read_resource("live", "test", "live/resource")
                .unwrap()
                .is_none()
        );
        // Independently inspect the server: missing local state alone proves nothing.
        // KMS intentionally schedules deletion rather than immediately removing a key.
        verify_removed(&floci, case.symbol, &case.changed, &outputs).await;
        eprintln!(
            "{}: plan=create apply=1 reapply=0 change={} drift=true autofix=1 destroy=1 remote=verified",
            case.symbol, update.applied[0].action
        );
    }
    // Also qualify the public bus.output("name") example, implicit graph edge
    // and reverse-order teardown against a custom (not default) event bus.
    let mut engine = VrealmEngine::new(EngineConfig {
        project: "live".into(),
        stage: "test".into(),
        state_root: root.path().join("eventbridge-graph"),
        age_party: AgeParty::generate().unwrap(),
        telemetry_sink: Arc::new(InMemoryTelemetrySink::new(128)),
    })
    .unwrap();
    fs::write(
        &entry,
        format!(
            r#"import {{ aws }} from "./aws/mod.ts";
        const config = {{ region: "us-east-1", endpointUrl: {} }};
        const bus = aws.eventBus("z-bus", {{ ...config, name: "live-bound-bus" }});
        aws.eventRule("a-rule", {{ ...config, name: "live-bound-rule",
            eventBusName: bus.output("name"), eventPattern: {{ source: ["live.bound"] }} }});
        "#,
            serde_json::to_string(&floci.endpoint).unwrap()
        ),
    )
    .unwrap();
    let topology = engine.load(&entry).await.unwrap();
    assert_eq!(topology.apply_order, ["z-bus", "a-rule"]);
    assert_eq!(
        engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap()
            .applied
            .len(),
        2
    );
    assert!(
        engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap()
            .applied
            .is_empty()
    );
    let rule = floci
        .json(
            "events",
            "AWSEvents.DescribeRule",
            json!({
                "Name":"live-bound-rule", "EventBusName":"live-bound-bus"
            }),
        )
        .await;
    assert_eq!(rule["EventBusName"], "live-bound-bus");
    assert_eq!(
        engine.destroy().await.unwrap().destroyed,
        ["a-rule", "z-bus"]
    );
    verify_removed(
        &floci,
        "eventBus",
        &json!({"name":"live-bound-bus"}),
        &Value::Null,
    )
    .await;
    eprintln!("eventBridge graph: bus output reference, no-op and reverse-order destroy verified");
    floci.cleanup();
}

//! Mandatory wave-two AWS qualification against a private live Floci, never cloud AWS.
//! No Docker socket is mounted: EC2/ECS/Lambda are control-plane, not workload, tests.

use std::{fs, path::Path, process::Command, sync::Arc, time::Duration};

use reqwest::{Client, Method};
use serde_json::{Value, json};
use vrealm_core::InMemoryTelemetrySink;
use vrealm_js::{EngineConfig, ExecutionMode, OnDrift, PlanAction, VrealmEngine};
use vrealm_state::{AgeParty, LocalFsBackend, StateBackend};

const IMAGE: &str = "floci/floci:latest";
const AUTH: &str = "AWS4-HMAC-SHA256 Credential=000000000000/20000101/us-east-1/__SERVICE__/aws4_request, SignedHeaders=host, Signature=00";
// Non-secret source: def handler(event, context): return {}.
const ZIP: &str = "UEsDBBQAAAAAABJvil23g1YTKwAAACsAAAAIAAAAaW5kZXgucHlkZWYgaGFuZGxlcihldmVudCwgY29udGV4dCk6CiAgICByZXR1cm4ge30KUEsBAhQDFAAAAAAAEm+KXbeDVhMrAAAAKwAAAAgAAAAAAAAAAAAAAIABAAAAAGluZGV4LnB5UEsFBgAAAAABAAEANgAAAFEAAAAAAA==";
const ECS: &str = "AmazonEC2ContainerServiceV20141113";
const COGNITO: &str = "AWSCognitoIdentityProviderService";

fn docker(args: &[&str]) -> String {
    let output = Command::new("docker")
        .args(args)
        .output()
        .expect("Docker required");
    assert!(output.status.success(), "Docker command failed");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

struct Floci {
    id: String,
    endpoint: String,
    client: Client,
}
impl Drop for Floci {
    fn drop(&mut self) {
        if !self.id.is_empty()
            && !Command::new("docker")
                .args(["rm", "-f", "-v", &self.id])
                .output()
                .is_ok_and(|output| output.status.success())
        {
            eprintln!("Scoped Floci cleanup failed");
        }
    }
}
impl Floci {
    async fn start() -> Self {
        let mut server = Self {
            id: docker(&["create", "--publish", "127.0.0.1::4566", IMAGE]),
            endpoint: String::new(),
            client: Client::builder()
                .timeout(Duration::from_secs(15))
                .build()
                .unwrap(),
        };
        docker(&["start", &server.id]);
        let port = docker(&["port", &server.id, "4566/tcp"]);
        assert!(port.starts_with("127.0.0.1:"));
        server.endpoint = format!("http://{port}");
        tokio::time::timeout(Duration::from_secs(60), async {
            loop {
                if server
                    .client
                    .get(format!("{}/_localstack/health", server.endpoint))
                    .send()
                    .await
                    .is_ok_and(|response| response.status().is_success())
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .expect("Floci readiness deadline");
        eprintln!(
            "Live Floci image: {}",
            docker(&["inspect", "--format", "{{.Image}}", &server.id])
        );
        server
    }
    async fn rest(&self, service: &str, method: Method, path: &str, body: &str) -> (u16, String) {
        let response = self
            .client
            .request(method, format!("{}{path}", self.endpoint))
            .header("authorization", AUTH.replace("__SERVICE__", service))
            .header(
                "content-type",
                if service == "route53" {
                    "application/xml"
                } else {
                    "application/json"
                },
            )
            .body(body.to_owned())
            .send()
            .await
            .unwrap();
        (response.status().as_u16(), response.text().await.unwrap())
    }
    async fn rest_ok(&self, service: &str, method: Method, path: &str, body: &str) -> String {
        let (status, text) = self.rest(service, method, path, body).await;
        assert!(
            (200..300).contains(&status),
            "{service} REST status={status}: {text}"
        );
        text
    }
    async fn query_raw(
        &self,
        service: &str,
        action: &str,
        params: &[(&str, &str)],
    ) -> (u16, String) {
        let version = if service == "ec2" {
            "2016-11-15"
        } else {
            "2010-05-08"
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
        (response.status().as_u16(), response.text().await.unwrap())
    }
    async fn query(&self, service: &str, action: &str, params: &[(&str, &str)]) -> String {
        let (status, text) = self.query_raw(service, action, params).await;
        assert!(
            (200..300).contains(&status),
            "{service} {action} status={status}: {text}"
        );
        text
    }
    async fn json_raw(&self, service: &str, action: &str, body: Value) -> (u16, Value) {
        let prefix = if service == "ecs" { ECS } else { COGNITO };
        let response = self
            .client
            .post(&self.endpoint)
            .header("authorization", AUTH.replace("__SERVICE__", service))
            .header("x-amz-target", format!("{prefix}.{action}"))
            .header("content-type", "application/x-amz-json-1.1")
            .json(&body)
            .send()
            .await
            .unwrap();
        let status = response.status().as_u16();
        let text = response.text().await.unwrap();
        (
            status,
            if text.is_empty() {
                Value::Null
            } else {
                serde_json::from_str(&text).unwrap()
            },
        )
    }
    async fn json(&self, service: &str, action: &str, body: Value) -> Value {
        let (status, value) = self.json_raw(service, action, body).await;
        assert!(
            (200..300).contains(&status),
            "{service} {action} status={status}: {value}"
        );
        value
    }
}

fn xml(text: &str, tag: &str) -> String {
    text.split_once(&format!("<{tag}>"))
        .unwrap_or_else(|| panic!("Missing XML {tag}"))
        .1
        .split_once(&format!("</{tag}>"))
        .unwrap()
        .0
        .to_owned()
}
fn string(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap().to_owned()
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

struct Fixtures {
    zone: String,
    vpc: String,
    subnet: String,
    task: String,
    role: String,
    policies: [String; 2],
    pool: String,
}
impl Fixtures {
    async fn setup(server: &Floci) -> Self {
        let zone = server.rest_ok("route53", Method::POST, "/2013-04-01/hostedzone",
            "<CreateHostedZoneRequest><Name>fixture.test</Name><CallerReference>fixture-zone</CallerReference></CreateHostedZoneRequest>").await;
        let vpc = xml(
            &server
                .query("ec2", "CreateVpc", &[("CidrBlock", "10.42.0.0/16")])
                .await,
            "vpcId",
        );
        let subnet = xml(
            &server
                .query(
                    "ec2",
                    "CreateSubnet",
                    &[
                        ("VpcId", &vpc),
                        ("CidrBlock", "10.42.1.0/24"),
                        ("AvailabilityZone", "us-east-1a"),
                    ],
                )
                .await,
            "subnetId",
        );
        server
            .json(
                "ecs",
                "CreateCluster",
                json!({"clusterName":"fixture-cluster"}),
            )
            .await;
        let task = server.json("ecs", "RegisterTaskDefinition", json!({"family":"fixture-task", "containerDefinitions":[{"name":"worker","image":"busybox:latest","essential":true}]})).await;
        let role = server.query("iam", "CreateRole", &[("RoleName","fixture-role"),("AssumeRolePolicyDocument",r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"Service":"lambda.amazonaws.com"},"Action":"sts:AssumeRole"}]}"#)]).await;
        let mut policies = [String::new(), String::new()];
        for (index, name) in ["fixture-policy-a", "fixture-policy-b"]
            .into_iter()
            .enumerate()
        {
            policies[index] = xml(
                &server
                    .query(
                        "iam",
                        "CreatePolicy",
                        &[
                            ("PolicyName", name),
                            (
                                "PolicyDocument",
                                r#"{"Version":"2012-10-17","Statement":[]}"#,
                            ),
                        ],
                    )
                    .await,
                "Arn",
            );
        }
        let pool = server
            .json(
                "cognito-idp",
                "CreateUserPool",
                json!({"PoolName":"fixture-pool"}),
            )
            .await;
        Self {
            zone: xml(&zone, "Id").trim_start_matches("/hostedzone/").into(),
            vpc,
            subnet,
            task: string(&task["taskDefinition"], "taskDefinitionArn"),
            role: xml(&role, "Arn"),
            policies,
            pool: string(&pool["UserPool"], "Id"),
        }
    }
    async fn teardown(&self, server: &Floci) {
        server
            .json(
                "cognito-idp",
                "DeleteUserPool",
                json!({"UserPoolId":self.pool}),
            )
            .await;
        for arn in &self.policies {
            server
                .query("iam", "DeletePolicy", &[("PolicyArn", arn)])
                .await;
        }
        server
            .query("iam", "DeleteRole", &[("RoleName", "fixture-role")])
            .await;
        server
            .json(
                "ecs",
                "DeregisterTaskDefinition",
                json!({"taskDefinition":self.task}),
            )
            .await;
        server
            .json("ecs", "DeleteCluster", json!({"cluster":"fixture-cluster"}))
            .await;
        server
            .query("ec2", "DeleteSubnet", &[("SubnetId", &self.subnet)])
            .await;
        server
            .query("ec2", "DeleteVpc", &[("VpcId", &self.vpc)])
            .await;
        server
            .rest_ok(
                "route53",
                Method::DELETE,
                &format!("/2013-04-01/hostedzone/{}", self.zone),
                "",
            )
            .await;
    }
}

struct Case {
    symbol: &'static str,
    initial: Value,
    changed: Value,
}
fn cases(f: &Fixtures) -> Vec<Case> {
    let mut cases = vec![
        Case {
            symbol: "hostedZone",
            initial: json!({"name":"live.test","callerReference":"live-zone","comment":"initial"}),
            changed: json!({"name":"live.test","callerReference":"live-zone","comment":"updated"}),
        },
        Case {
            symbol: "recordSet",
            initial: json!({"hostedZoneId":f.zone,"name":"worker.fixture.test","type":"A","ttl":60,"records":["192.0.2.1"]}),
            changed: json!({"hostedZoneId":f.zone,"name":"worker.fixture.test","type":"A","ttl":120,"records":["192.0.2.2"]}),
        },
        Case {
            symbol: "vpc",
            initial: json!({"cidrBlock":"10.43.0.0/16","name":"initial"}),
            changed: json!({"cidrBlock":"10.43.0.0/16","name":"updated"}),
        },
        Case {
            symbol: "subnet",
            initial: json!({"vpcId":f.vpc,"cidrBlock":"10.42.2.0/24","availabilityZone":"us-east-1a","name":"initial"}),
            changed: json!({"vpcId":f.vpc,"cidrBlock":"10.42.2.0/24","availabilityZone":"us-east-1a","name":"updated"}),
        },
        Case {
            symbol: "securityGroup",
            initial: json!({"vpcId":f.vpc,"groupName":"live-group","description":"managed","name":"initial"}),
            changed: json!({"vpcId":f.vpc,"groupName":"live-group","description":"managed","name":"updated"}),
        },
        Case {
            symbol: "ec2Instance",
            initial: json!({"subnetId":f.subnet,"imageId":"ami-12345678","instanceType":"t3.micro","name":"initial"}),
            changed: json!({"subnetId":f.subnet,"imageId":"ami-12345678","instanceType":"t3.micro","name":"updated"}),
        },
        Case {
            symbol: "ecsCluster",
            initial: json!({"name":"live-cluster-initial"}),
            changed: json!({"name":"live-cluster-updated"}),
        },
        Case {
            symbol: "ecsTaskDefinition",
            initial: json!({"family":"live-task","containerDefinitions":[{"name":"worker","image":"busybox:1.36","essential":true}]}),
            changed: json!({"family":"live-task","containerDefinitions":[{"name":"worker","image":"busybox:latest","essential":true}]}),
        },
        Case {
            symbol: "ecsService",
            initial: json!({"cluster":"fixture-cluster","name":"live-service","taskDefinition":f.task,"desiredCount":0}),
            changed: json!({"cluster":"fixture-cluster","name":"live-service","taskDefinition":f.task,"desiredCount":0}),
        },
        Case {
            symbol: "lambdaFunction",
            initial: json!({"name":"live-function","role":f.role,"runtime":"python3.12","handler":"index.handler","zipFile":ZIP,"description":"initial"}),
            changed: json!({"name":"live-function","role":f.role,"runtime":"python3.12","handler":"index.handler","zipFile":ZIP,"description":"updated"}),
        },
        Case {
            symbol: "iamUser",
            initial: json!({"name":"live-user-initial"}),
            changed: json!({"name":"live-user-updated"}),
        },
        Case {
            symbol: "iamPolicy",
            initial: json!({"name":"live-policy","document":{"Version":"2012-10-17","Statement":[]}}),
            changed: json!({"name":"live-policy","document":{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":"s3:ListAllMyBuckets","Resource":"*"}]}}),
        },
        Case {
            symbol: "iamRolePolicyAttachment",
            initial: json!({"roleName":"fixture-role","policyArn":f.policies[0]}),
            changed: json!({"roleName":"fixture-role","policyArn":f.policies[1]}),
        },
        Case {
            symbol: "cognitoUserPool",
            initial: json!({"name":"live-pool","mfaConfiguration":"OFF"}),
            changed: json!({"name":"live-pool","mfaConfiguration":"OPTIONAL"}),
        },
        Case {
            symbol: "cognitoUserPoolClient",
            initial: json!({"userPoolId":f.pool,"name":"initial"}),
            changed: json!({"userPoolId":f.pool,"name":"updated"}),
        },
    ];
    // Zero desired tasks avoids a Docker socket or workload launch. Exercise a real
    // service update by changing its task revision instead of pretending to run tasks.
    cases
        .iter_mut()
        .find(|case| case.symbol == "ecsService")
        .unwrap()
        .initial["taskDefinition"] = json!("fixture-drift-task");
    cases
}

fn ec2_lookup(symbol: &str) -> (&str, &str, &str, &str) {
    match symbol {
        "vpc" => ("DescribeVpcs", "VpcId.1", "vpcId", "InvalidVpcID.NotFound"),
        "subnet" => (
            "DescribeSubnets",
            "SubnetId.1",
            "subnetId",
            "InvalidSubnetID.NotFound",
        ),
        "securityGroup" => (
            "DescribeSecurityGroups",
            "GroupId.1",
            "groupId",
            "InvalidGroup.NotFound",
        ),
        "ec2Instance" => (
            "DescribeInstances",
            "InstanceId.1",
            "instanceId",
            "InvalidInstanceID.NotFound",
        ),
        _ => panic!("Not an EC2 resource"),
    }
}
// Independent server assertions: the provider/state file is never the authority
// for success or deletion. INACTIVE and terminated are deliberate tombstones.
async fn verify(server: &Floci, case: &Case, props: &Value, state: &Value, removed: bool) {
    let name = props["name"].as_str().unwrap_or_default();
    match case.symbol {
        "hostedZone" | "recordSet" => {
            let id = if case.symbol == "hostedZone" {
                string(state, "id")
            } else {
                string(props, "hostedZoneId")
            };
            let suffix = if case.symbol == "recordSet" {
                "/rrset"
            } else {
                ""
            };
            let (status, text) = server
                .rest(
                    "route53",
                    Method::GET,
                    &format!("/2013-04-01/hostedzone/{id}{suffix}"),
                    "",
                )
                .await;
            if case.symbol == "hostedZone" && removed {
                assert_eq!(status, 404);
                assert!(text.contains("NoSuchHostedZone"));
            } else {
                assert_eq!(status, 200);
                if case.symbol == "hostedZone" {
                    assert!(text.contains("<Comment>updated</Comment>"));
                } else if removed {
                    assert!(!text.contains(name), "Record still present");
                } else {
                    assert!(text.contains("<TTL>120</TTL>") && text.contains("192.0.2.2"));
                }
            }
        }
        "vpc" | "subnet" | "securityGroup" | "ec2Instance" => {
            let (action, key, tag, missing) = ec2_lookup(case.symbol);
            let id = string(state, "id");
            let (status, text) = server.query_raw("ec2", action, &[(key, &id)]).await;
            if removed {
                if case.symbol == "ec2Instance" && status == 200 {
                    assert!(text.contains("<name>terminated</name>"));
                } else if status == 200 {
                    assert!(!text.contains(&format!("<{tag}>{id}</{tag}>")));
                } else {
                    assert!(text.contains(missing));
                }
            } else {
                assert_eq!(status, 200);
                assert_eq!(xml(&text, tag), id);
                assert!(text.contains("<key>Name</key><value>updated</value>"));
            }
        }
        "ecsCluster" => {
            let value = server
                .json("ecs", "DescribeClusters", json!({"clusters":[name]}))
                .await;
            if removed {
                assert!(
                    value["clusters"].as_array().unwrap().is_empty()
                        || value["clusters"][0]["status"] == "INACTIVE"
                );
            } else {
                assert_eq!(value["clusters"][0]["clusterName"], name);
                assert_eq!(value["clusters"][0]["status"], "ACTIVE");
            }
        }
        "ecsTaskDefinition" => {
            let value = server
                .json(
                    "ecs",
                    "DescribeTaskDefinition",
                    json!({"taskDefinition":state["arn"]}),
                )
                .await;
            assert_eq!(
                value["taskDefinition"]["status"],
                if removed { "INACTIVE" } else { "ACTIVE" }
            );
            if !removed {
                assert_eq!(
                    value["taskDefinition"]["containerDefinitions"][0]["image"],
                    "busybox:latest"
                );
            }
        }
        "ecsService" => {
            let value = server
                .json(
                    "ecs",
                    "DescribeServices",
                    json!({"cluster":props["cluster"],"services":[name]}),
                )
                .await;
            if removed {
                assert!(
                    value["services"].as_array().unwrap().is_empty()
                        || value["services"][0]["status"] == "INACTIVE"
                );
            } else {
                assert_eq!(value["services"][0]["desiredCount"], 0);
                assert_eq!(
                    value["services"][0]["taskDefinition"],
                    props["taskDefinition"]
                );
            }
        }
        "lambdaFunction" => {
            let (status, text) = server
                .rest(
                    "lambda",
                    Method::GET,
                    &format!("/2015-03-31/functions/{name}"),
                    "",
                )
                .await;
            if removed {
                assert_eq!(status, 404);
            } else {
                assert_eq!(status, 200);
                let value: Value = serde_json::from_str(&text).unwrap();
                assert_eq!(value["Configuration"]["Description"], "updated");
                assert_eq!(value["Configuration"]["Role"], props["role"]);
                assert_eq!(value["Configuration"]["Runtime"], props["runtime"]);
                assert_eq!(value["Configuration"]["Handler"], props["handler"]);
                assert_eq!(value["Configuration"]["CodeSha256"], state["codeSha256"]);
            }
        }
        "iamUser" | "iamPolicy" => {
            let (action, key, id) = if case.symbol == "iamUser" {
                ("GetUser", "UserName", name.to_owned())
            } else {
                ("GetPolicy", "PolicyArn", string(state, "arn"))
            };
            let (status, text) = server.query_raw("iam", action, &[(key, &id)]).await;
            if removed {
                assert_eq!(status, 404);
                assert!(text.contains("NoSuchEntity"));
            } else {
                assert_eq!(status, 200);
                if case.symbol == "iamPolicy" {
                    let document = server
                        .query(
                            "iam",
                            "GetPolicyVersion",
                            &[
                                ("PolicyArn", &id),
                                ("VersionId", &xml(&text, "DefaultVersionId")),
                            ],
                        )
                        .await;
                    assert!(document.contains("s3:ListAllMyBuckets"));
                } else {
                    assert_eq!(xml(&text, "UserName"), name);
                }
            }
        }
        "iamRolePolicyAttachment" => {
            let text = server
                .query(
                    "iam",
                    "ListAttachedRolePolicies",
                    &[("RoleName", props["roleName"].as_str().unwrap())],
                )
                .await;
            assert_eq!(
                text.contains(props["policyArn"].as_str().unwrap()),
                !removed
            );
        }
        "cognitoUserPool" | "cognitoUserPoolClient" => {
            let (action, body, field) = if case.symbol == "cognitoUserPool" {
                (
                    "DescribeUserPool",
                    json!({"UserPoolId":state["id"]}),
                    "UserPool",
                )
            } else {
                (
                    "DescribeUserPoolClient",
                    json!({"UserPoolId":props["userPoolId"],"ClientId":state["id"]}),
                    "UserPoolClient",
                )
            };
            let (status, value) = server.json_raw("cognito-idp", action, body).await;
            if removed {
                assert!(!(200..300).contains(&status));
                assert!(
                    value["__type"]
                        .as_str()
                        .unwrap()
                        .ends_with("ResourceNotFoundException")
                );
            } else {
                assert_eq!(status, 200);
                if field == "UserPool" {
                    assert_eq!(value[field]["MfaConfiguration"], "OPTIONAL");
                } else {
                    assert_eq!(value[field]["ClientName"], "updated");
                    assert!(
                        state.get("ClientSecret").is_none() && state.get("clientSecret").is_none()
                    );
                }
            }
        }
        _ => panic!("Missing independent verification"),
    }
}

async fn out_of_band(server: &Floci, case: &Case, state: &Value) {
    let props = &case.changed;
    match case.symbol {
        "hostedZone" => {
            server.rest_ok("route53", Method::POST, &format!("/2013-04-01/hostedzone/{}", string(state, "id")),
                "<UpdateHostedZoneCommentRequest><Comment>out-of-band</Comment></UpdateHostedZoneCommentRequest>").await;
        }
        "recordSet" => {
            server.rest_ok("route53", Method::POST, &format!("/2013-04-01/hostedzone/{}/rrset", string(props, "hostedZoneId")),
                "<ChangeResourceRecordSetsRequest><ChangeBatch><Changes><Change><Action>UPSERT</Action><ResourceRecordSet><Name>worker.fixture.test</Name><Type>A</Type><TTL>999</TTL><ResourceRecords><ResourceRecord><Value>192.0.2.99</Value></ResourceRecord></ResourceRecords></ResourceRecordSet></Change></Changes></ChangeBatch></ChangeResourceRecordSetsRequest>").await;
        }
        "vpc" | "subnet" | "securityGroup" | "ec2Instance" => {
            server
                .query(
                    "ec2",
                    "CreateTags",
                    &[
                        ("ResourceId.1", state["id"].as_str().unwrap()),
                        ("Tag.1.Key", "Name"),
                        ("Tag.1.Value", "out-of-band"),
                    ],
                )
                .await;
        }
        "ecsCluster" => {
            server
                .json("ecs", "DeleteCluster", json!({"cluster":props["name"]}))
                .await;
        }
        "ecsTaskDefinition" => {
            server
                .json(
                    "ecs",
                    "DeregisterTaskDefinition",
                    json!({"taskDefinition":state["arn"]}),
                )
                .await;
        }
        "ecsService" => {
            // A second, real revision is installed by the test before this call.
            server.json("ecs", "UpdateService", json!({"cluster":props["cluster"],"service":props["name"],"taskDefinition":"fixture-drift-task","desiredCount":0})).await;
        }
        "lambdaFunction" => {
            server
                .rest_ok(
                    "lambda",
                    Method::PUT,
                    "/2015-03-31/functions/live-function/configuration",
                    r#"{"Description":"out-of-band","Handler":"index.drift"}"#,
                )
                .await;
        }
        "iamUser" => {
            server
                .query(
                    "iam",
                    "DeleteUser",
                    &[("UserName", props["name"].as_str().unwrap())],
                )
                .await;
        }
        "iamPolicy" => {
            server
                .query(
                    "iam",
                    "CreatePolicyVersion",
                    &[
                        ("PolicyArn", state["arn"].as_str().unwrap()),
                        (
                            "PolicyDocument",
                            r#"{"Version":"2012-10-17","Statement":[]}"#,
                        ),
                        ("SetAsDefault", "true"),
                    ],
                )
                .await;
        }
        "iamRolePolicyAttachment" => {
            server
                .query(
                    "iam",
                    "DetachRolePolicy",
                    &[
                        ("RoleName", props["roleName"].as_str().unwrap()),
                        ("PolicyArn", props["policyArn"].as_str().unwrap()),
                    ],
                )
                .await;
        }
        "cognitoUserPool" => {
            server
                .json(
                    "cognito-idp",
                    "UpdateUserPool",
                    json!({"UserPoolId":state["id"],"MfaConfiguration":"OFF"}),
                )
                .await;
        }
        "cognitoUserPoolClient" => {
            server.json("cognito-idp", "UpdateUserPoolClient", json!({"UserPoolId":props["userPoolId"],"ClientId":state["id"],"ClientName":"out-of-band"})).await;
        }
        _ => panic!("Missing drift fixture"),
    }
}

#[tokio::test]
async fn live_floci_aws_w2_15_resources_lifecycle() {
    // Required prerequisites are fatal, never silently skipped.
    let server = Floci::start().await;
    let fixtures = Fixtures::setup(&server).await;
    let drift_task = server.json("ecs", "RegisterTaskDefinition", json!({"family":"fixture-drift-task", "containerDefinitions":[{"name":"worker","image":"busybox:1.36","essential":true}]})).await;
    let root = tempfile::tempdir().unwrap();
    copy_provider(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../providers/aws"),
        &root.path().join("aws"),
    );
    let entry = root.path().join("entry.ts");
    for case in cases(&fixtures) {
        eprintln!("{}: starting lifecycle", case.symbol);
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
                serde_json::to_string(&server.endpoint).unwrap()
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
        assert_eq!(
            engine
                .apply(ExecutionMode::Strict, OnDrift::Autofix)
                .await
                .unwrap()
                .applied
                .len(),
            1,
            "{}",
            case.symbol
        );
        let noop = engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap();
        assert!(noop.applied.is_empty(), "{} reapply: {noop:?}", case.symbol);
        let initial_state = backend
            .read_resource("live", "test", "live/resource")
            .unwrap()
            .unwrap()["outputs"]
            .clone();
        fs::write(&entry, source(&case.changed)).unwrap();
        engine.load(&entry).await.unwrap();
        let plan = engine
            .plan(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap();
        assert!(
            matches!(
                plan.actions[0].action,
                PlanAction::Update { .. } | PlanAction::Replace { .. }
            ),
            "{} change: {plan:?}",
            case.symbol
        );
        let update = engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap();
        assert_eq!(update.applied.len(), 1);
        if matches!(plan.actions[0].action, PlanAction::Replace { .. }) {
            verify(&server, &case, &case.initial, &initial_state, true).await;
        }
        let outputs = backend
            .read_resource("live", "test", "live/resource")
            .unwrap()
            .unwrap()["outputs"]
            .clone();
        verify(&server, &case, &case.changed, &outputs, false).await;
        assert!(
            engine
                .plan(ExecutionMode::Strict, OnDrift::Autofix)
                .await
                .unwrap()
                .is_noop(),
            "{} after update",
            case.symbol
        );
        out_of_band(&server, &case, &outputs).await;
        let drift = engine.drift().await.unwrap();
        assert!(drift.has_drift(), "{}: {drift:?}", case.symbol);
        let repair = engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap();
        assert_eq!(repair.applied.len(), 1, "{}: {repair:?}", case.symbol);
        let repaired = backend
            .read_resource("live", "test", "live/resource")
            .unwrap()
            .unwrap()["outputs"]
            .clone();
        if case.symbol == "ec2Instance" {
            assert_ne!(
                outputs["id"], repaired["id"],
                "Instance drift must recreate"
            );
            verify(&server, &case, &case.changed, &outputs, true).await;
        }
        verify(&server, &case, &case.changed, &repaired, false).await;
        assert!(
            engine
                .plan(ExecutionMode::Strict, OnDrift::Autofix)
                .await
                .unwrap()
                .is_noop(),
            "{} after repair",
            case.symbol
        );
        assert_eq!(engine.destroy().await.unwrap().destroyed, ["live/resource"]);
        assert!(
            backend
                .read_resource("live", "test", "live/resource")
                .unwrap()
                .is_none()
        );
        verify(&server, &case, &case.changed, &repaired, true).await;
        eprintln!(
            "{}: plan=create apply=1 reapply=0 change={} drift=true autofix=1 destroy=1 remote=verified",
            case.symbol, update.applied[0].action
        );
    }
    server
        .json(
            "ecs",
            "DeregisterTaskDefinition",
            json!({"taskDefinition":drift_task["taskDefinition"]["taskDefinitionArn"]}),
        )
        .await;
    fixtures.teardown(&server).await;
    eprintln!("fixtures: setup and reverse-order teardown verified");
    // Assert cleanup succeeds on the happy path; Drop still handles every panic.
    docker(&["rm", "-f", "-v", &server.id]);
    let mut server = server;
    server.id.clear();
}

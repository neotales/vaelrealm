# RabbitMQ provider

Import `rabbitmq` from `./providers/rabbitmq/mod.ts`. Supply the management API `baseUrl`, `auth` with a `SecretRef` password, the resource `name`, and management API `properties`. Exchange and queue `vhost` defaults to `/`. RabbitMQ can reject changes to immutable exchange or queue properties; replace those resources instead. The user resource's `properties` must not contain plaintext credentials: the HTTP JSON body cannot resolve secret references.

User passwords cannot be provisioned or updated securely by this provider: HTTP JSON bodies do not resolve `SecretRef`. Manage user credentials separately. Changes to queue or exchange properties can be rejected by RabbitMQ rather than applied in place. Reads do not populate `observedInputs`, so property drift is not detected.

# RabbitMQ provider

**Experimental (Wave 2): not independently lifecycle-qualified.** Read outputs
include management metadata absent from mutation outputs, which may produce
perpetual strict drift.

Import `rabbitmq` from `./providers/rabbitmq/mod.ts`. Supply the management API `baseUrl`, `auth` with a `SecretRef` password, the resource `name`, and management API `properties`. Exchange and queue `vhost` defaults to `/`. RabbitMQ can reject changes to immutable exchange or queue properties; replace those resources instead. The user resource's `properties` must not contain plaintext credentials.

The HTTP host substitutes `SecretRef` in JSON bodies at the wire boundary.
This does not automatically seal ordinary inputs or returned values in state;
secure user-password management is not provided. Manage credentials separately.
Changes to queue or exchange properties can be rejected rather than applied in place.

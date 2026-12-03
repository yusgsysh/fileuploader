use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("users", |table| {
            table.id();
            table.string("name");
            table.string("username").unique();
            table.string("email").nullable().unique();
            table.string("password");
            table.string("legacy_hash").nullable();
            table.string("legacy_salt").nullable();
            table.big_integer("legacy_iterations").nullable();
            table.remember_token();
            table.timestamps();
        })
        .await
}

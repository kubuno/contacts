//! Demo mode (`KUBUNO_DEMO_MODE=1`, set by the core on a public demo instance).
//!
//! The contacts module makes no outbound connection of its own (CardDAV is
//! inbound only, import and export are file transfers), so there is nothing to
//! refuse. In the demo, every user simply gets a small fictional address book on
//! first access ([`ensure_demo_contacts`]), all on reserved example domains.

use std::{collections::HashSet, sync::Mutex};

use axum::{body::Body, extract::{Request, State}, middleware::Next, response::Response};
use kubuno_db::params;
use uuid::Uuid;

use crate::{
    errors::Result,
    middleware::ContactsUser,
    models::contact::{ContactField, CreateContactDto, DateField},
    services::contact_service,
    state::AppState,
};

/// Users whose sample data was checked during this process lifetime.
static SEEDED: Mutex<Option<HashSet<Uuid>>> = Mutex::new(None);

/// Layer (placed behind authentication) preparing the sample data of the
/// signed-in user. A no-op outside the demo.
pub async fn demo_guard(State(state): State<AppState>, req: Request<Body>, next: Next) -> Response {
    if state.settings.demo_mode {
        if let Some(user) = req.extensions().get::<ContactsUser>().cloned() {
            ensure_demo_contacts(&state, &user).await;
        }
    }
    next.run(req).await
}

/// Deterministic contact id: two concurrent first accesses collide on the
/// primary key, so only one of them seeds.
fn demo_contact_id(user_id: Uuid, index: u128) -> Uuid {
    Uuid::from_u128(user_id.as_u128() ^ (0x6b75_6275_6e6f_2d64_656d_6f2d_6374_0000 + index))
}

/// Creates the sample contacts of a user who has none. Failures are logged:
/// sample data must never block the address book.
pub async fn ensure_demo_contacts(state: &AppState, user: &ContactsUser) {
    {
        let mut guard = match SEEDED.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        if !guard.get_or_insert_with(HashSet::new).insert(user.id) {
            return;
        }
    }
    if let Err(e) = seed(state, user).await {
        tracing::warn!(error = %e, user_id = %user.id, "Demo contacts not created");
    }
}

async fn seed(state: &AppState, user: &ContactsUser) -> Result<()> {
    let count_expr = state.db.backend().count_bigint("*");
    let n: i64 = state
        .db
        .fetch_scalar(
            &format!("SELECT {count_expr} FROM contacts.contacts WHERE owner_id = $1"),
            params![user.id],
        )
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "Demo contacts lookup failed");
            e
        })?;
    if n > 0 {
        return Ok(());
    }
    for (i, s) in SAMPLES.iter().enumerate() {
        let dto = sample_dto(demo_contact_id(user.id, i as u128), s);
        if let Err(e) = contact_service::create_contact(&state.db, user.id, &dto).await {
            tracing::warn!(error = %e, name = s.given, "Demo contact not created");
        }
    }
    tracing::info!(user_id = %user.id, "Demo contacts created");
    Ok(())
}

fn field(label: &str, kind: &str, value: &str) -> ContactField {
    ContactField { label: Some(label.to_string()), value: value.to_string(), field_type: kind.to_string() }
}

fn sample_dto(id: Uuid, s: &Sample) -> CreateContactDto {
    CreateContactDto {
        id: Some(id),
        given_name: Some(s.given.to_string()),
        family_name: Some(s.family.to_string()),
        organization: Some(s.org.to_string()),
        job_title: Some(s.title.to_string()),
        avatar_color: Some(s.color.to_string()),
        emails: vec![field("Travail", "work", s.email)],
        phones: vec![field("Mobile", "mobile", s.phone)],
        dates: s
            .birthday
            .map(|d| vec![DateField { label: Some("Anniversaire".into()), field_type: "birthday".into(), value: d.into() }])
            .unwrap_or_default(),
        notes: Some("Contact fictif de la démo.".to_string()),
        is_starred: Some(s.starred),
        ..Default::default()
    }
}

struct Sample {
    given: &'static str,
    family: &'static str,
    org: &'static str,
    title: &'static str,
    email: &'static str,
    /// Reserved fictional number range (0 1 99 00 xx xx).
    phone: &'static str,
    birthday: Option<&'static str>,
    color: &'static str,
    starred: bool,
}

const SAMPLES: &[Sample] = &[
    Sample { given: "Marion", family: "Lefèvre", org: "Atelier Lumière", title: "Designer", email: "marion.lefevre@example.com", phone: "+33 1 99 00 12 01", birthday: Some("1990-03-14"), color: "#4D38DB", starred: true },
    Sample { given: "Julien", family: "Moreau", org: "Moreau Conseil", title: "Consultant", email: "julien.moreau@example.com", phone: "+33 1 99 00 12 02", birthday: Some("1987-09-02"), color: "#0F9D8A", starred: true },
    Sample { given: "Sofia", family: "Rossi", org: "Studio Rossi", title: "Architecte", email: "sofia.rossi@example.org", phone: "+39 02 0000 0103", birthday: None, color: "#D9534F", starred: false },
    Sample { given: "Thomas", family: "Bernard", org: "Bernard & Fils", title: "Gérant", email: "thomas.bernard@example.com", phone: "+33 1 99 00 12 04", birthday: Some("1975-12-24"), color: "#F0A30A", starred: false },
    Sample { given: "Amina", family: "Diallo", org: "Association Les Quais", title: "Coordinatrice", email: "amina.diallo@example.org", phone: "+33 1 99 00 12 05", birthday: None, color: "#1A73E8", starred: false },
    Sample { given: "Lucas", family: "Martin", org: "Example Corp", title: "Développeur", email: "lucas.martin@example.com", phone: "+33 1 99 00 12 06", birthday: Some("1993-06-30"), color: "#7B61FF", starred: false },
    Sample { given: "Emma", family: "Petit", org: "Librairie du Port", title: "Libraire", email: "emma.petit@example.org", phone: "+33 1 99 00 12 07", birthday: None, color: "#E83E8C", starred: false },
    Sample { given: "Hugo", family: "Garnier", org: "Example Corp", title: "Comptable", email: "hugo.garnier@example.com", phone: "+33 1 99 00 12 08", birthday: Some("1982-01-19"), color: "#20C997", starred: false },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contact_ids_are_stable_and_distinct() {
        let u = Uuid::new_v4();
        assert_eq!(demo_contact_id(u, 0), demo_contact_id(u, 0));
        assert_ne!(demo_contact_id(u, 0), demo_contact_id(u, 1));
        assert_ne!(demo_contact_id(u, 0), demo_contact_id(Uuid::new_v4(), 0));
    }

    #[test]
    fn samples_only_use_reserved_domains() {
        for s in SAMPLES {
            let domain = s.email.rsplit('@').next().unwrap_or("");
            assert!(domain == "example.com" || domain == "example.org", "{}", s.email);
        }
    }

    #[test]
    fn sample_dto_carries_the_fields() {
        let dto = sample_dto(Uuid::new_v4(), &SAMPLES[0]);
        assert_eq!(dto.emails.len(), 1);
        assert_eq!(dto.given_name.as_deref(), Some("Marion"));
        assert_eq!(dto.is_starred, Some(true));
    }
}

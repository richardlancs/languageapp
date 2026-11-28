import { Link } from 'react-router';

export function Welcome() {
  return (
    <section aria-labelledby="welcome-h">
      <h1 id="welcome-h">Speak English clearly, with a coach that listens</h1>
      <p className="lead">
        Say a word or sentence, and see each sound you got right, and the one or two to work on next, with a tip made for
        speakers of your language.
      </p>
      <div className="actions">
        <Link className="btn primary" to="/signup">
          Get started
        </Link>
        <Link className="btn" to="/login">
          I have an account
        </Link>
      </div>
    </section>
  );
}

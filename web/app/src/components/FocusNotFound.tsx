import { Link } from 'react-router';

/** "This session/conversation doesn't exist" with a way back. Focus screens have no app bar. */
export function FocusNotFound({ title, linkLabel, to }: { title: string; linkLabel: string; to: string }) {
  return (
    <section aria-labelledby="focus-nf">
      <h1 id="focus-nf">{title}</h1>
      <p className="lead">
        <Link className="btn" to={to}>
          {linkLabel}
        </Link>
      </p>
    </section>
  );
}

/** A missing id or a malformed one (the API answers 404 or 400): both mean "not found". */
export function isMissing(err: { status?: number; code: string }): boolean {
  return err.code === 'not_found' || err.status === 404 || err.status === 400 || err.code === 'bad_request';
}
